//! `--format json` for `lint` and `validate`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;
use workplace::json::{Json, read_json};

const SHOP: &str = "\
apiVersion: apps/v1
kind: Deployment
metadata: {name: web}
spec:
  replcias: 3
  selector: {matchLabels: {app: web}}
  template:
    metadata: {labels: {app: web}}
    spec:
      containers: [{name: web, image: nginx}]
      volumes: [{name: data, emptyDir: {}}]
---
apiVersion: v1
kind: Servcie
metadata: {name: web}
spec: {ports: [{port: 80}]}
";
const COMPOSE: &str = "\
services:
  web:
    image: nginx:1.27
    depends_on:
      - dbb
    volumes: ['dta:/secret']
  db:
    image: postgres:17
    environment:
      VERSION:
        3.10 # the old one
      PORT: 22:22
      DEBUG: no
      1e3: 1e3
volumes:
  data: {}
";

/// What the shell does with a command.
fn words(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut is_quoted = false;
    for letter in command.chars() {
        match (letter, words.last_mut()) {
            ('\'', _) => is_quoted = !is_quoted,
            (' ', _) if !is_quoted => words.push(String::new()),
            (letter, Some(word)) => word.push(letter),
            _ => {}
        }
    }
    words
}

fn findings(place: &Workplace, arguments: &[&str]) -> Vec<Json> {
    let mut all = arguments.to_vec();
    all.extend(["--format", "json"]);
    read_json(&place.run(&all).output).list().to_vec()
}

/// `RULE PATH MEANT COMMAND`, with - for null.
fn shown(finding: &Json) -> String {
    let field = |name: &str| match finding.get(name) {
        Json::Text(text) => text.clone(),
        _ => "-".into(),
    };
    [field("rule"), field("path"), field("meant"), field("command")].join(" ")
}

/// Without what only one of the two lists has. Where a new entry stands, only the command knows.
fn changes(list: &Json) -> Vec<Vec<(String, String)>> {
    let is_in_both = |name: &str| !["file", "document", "new", "new_line", "type", "comments"].contains(&name);
    let fields = |change: &Json| match change {
        Json::Map(fields) => {
            let fields = fields.iter().filter(|(name, _)| is_in_both(name));
            fields
                .map(|(name, value)| (name.clone(), format!("{value:?}")))
                .collect()
        }
        _ => Vec::new(),
    };
    list.list().iter().map(fields).collect()
}

#[test]
fn a_finding_has_the_command_that_repairs_it_and_what_it_changes() {
    for (name, text, command, expected) in [
        (
            "shop.yml",
            SHOP,
            "validate",
            vec![
                "unknown-key spec.replcias replicas confq rename shop.yml spec.replcias replicas --document Deployment/web",
                "wrong-value kind Service confq set shop.yml kind Service --document Servcie/web",
            ],
        ),
        (
            "compose.yml",
            COMPOSE,
            "validate",
            vec![
                "unknown-name services.web.depends_on[0] db confq set compose.yml 'services.web.depends_on[0]' db",
                "unknown-name services.web.volumes[0] data -",
            ],
        ),
        (
            "compose.yml",
            COMPOSE,
            "lint",
            vec![
                "lost-zero services.db.environment.VERSION - confq set compose.yml services.db.environment.VERSION 3.10 --text",
                "base-60 services.db.environment.PORT - confq set compose.yml services.db.environment.PORT 22:22 --text",
                "boolean-word services.db.environment.DEBUG - -",
                "number-or-text services.db.environment.1e3 - -",
                "number-or-text services.db.environment.1e3 - -",
            ],
        ),
        (
            "far.compose/compose.yml",
            "services:\n  web:\n    build:\n      tty: true\n      context: .\n",
            "validate",
            vec![
                "unknown-key services.web.build.tty - confq move far.compose/compose.yml services.web.build.tty services.web.tty",
            ],
        ),
        (
            "a b.yml",
            "x: 1\n  b: 2\nc: 3\n",
            "lint",
            vec!["syntax - - confq lint 'a b.yml' --repair"],
        ),
        (
            "a.json",
            "{\"a\": 1,\n \"b\": 12345678901234567890}\n",
            "lint",
            // the message does not repeat the number, because it could be a password
            vec!["rounded-number b - -"],
        ),
        (
            "page.md",
            "---\nversion: 1.10\n---\n- [x] a: b: *c\n",
            "lint",
            vec!["lost-zero version - confq set page.md version 1.10 --text"],
        ),
        (
            "play.yml",
            "a: {{ name }}\n",
            "lint",
            vec!["template-braces a - confq set play.yml a '{{ name }}' --text"],
        ),
    ] {
        let place = Workplace::new(&[(name, text)]);
        let found = findings(&place, &[command, name]);
        assert_eq!(found.iter().map(shown).collect::<Vec<_>>(), expected, "{name}");
        for finding in found
            .iter()
            .filter(|finding| matches!(finding.get("command"), Json::Text(_)))
        {
            place.write(name, text);
            let words = words(finding.get("command").text());
            let mut words: Vec<&str> = words.iter().skip(1).map(String::as_str).collect();
            words.extend(["--format", "json"]);
            let ran = place.run(&words);
            if words[0] != "lint" {
                let done = read_json(&ran.output);
                assert_eq!(changes(finding.get("changes")), changes(done.get("changes")));
            }
            let after = findings(&place, &[command, name]);
            assert_eq!(after.len(), found.len() - 1, "{after:?}");
            assert!(!after.iter().any(|other| shown(other) == shown(finding)), "{after:?}");
        }
    }
}

#[test]
fn a_missing_key_has_its_name_and_a_command_if_there_is_one_value() {
    let place = Workplace::new(&[
        (
            "schema.json",
            "{\"required\": [\"type\", \"port\"], \"properties\": {\"type\": {\"const\": \"web\"}, \"port\": {\"const\": 80},
            \"sub\": {\"required\": [\"a\", \"b\"], \"properties\": {\"a\": {\"const\": 1}}}, \"id\": {\"required\": [\"c\"],
            \"properties\": {\"c\": {\"const\": \"3\"}}}, \"n\": {\"required\": [\"d\"], \"properties\": {\"d\": {\"default\": 1}}}}}",
        ),
        ("own.yml", "x: 1\nsub: {}\nid: {}\nn: {}\n"),
    ]);
    let call = ["validate", "own.yml", "--schema", "schema.json"];
    let found = findings(&place, &call);
    let text = |json: &Json| json.text().to_string();
    let missing = |finding: &Json| finding.get("missing").list().iter().map(text).collect::<Vec<_>>();
    let missing: Vec<Vec<String>> = found.iter().map(missing).collect();
    assert_eq!(missing, [vec!["type", "port"], vec!["a", "b"], vec!["c"], vec!["d"]]);
    let command = "confq set own.yml type web port 80";
    // set would write a number in place of the text 3
    let expected = [
        format!("missing-key  - {command}"),
        "missing-key sub - -".into(),
        "missing-key id - -".into(),
        // a default is only a guess
        "missing-key n - -".into(),
    ];
    assert_eq!(found.iter().map(shown).collect::<Vec<_>>(), expected);
    let new = found[0].get("changes").list().iter();
    let new = new.map(|change| ["path", "change", "new"].map(|field| change.get(field).text()));
    assert_eq!(
        new.collect::<Vec<_>>(),
        [["type", "added", "web"], ["port", "added", "80"]]
    );
    let words = words(command);
    let words: Vec<&str> = words.iter().skip(1).map(String::as_str).collect();
    assert_eq!(place.run(&words).code, 0);
    assert_eq!(findings(&place, &call).len(), 3);
}

#[test]
fn what_nobody_can_repair_alike_has_no_command() {
    let place = Workplace::new(&[
        ("twins.yml", "a: {v: 1.10}\nb: 1\na: {v: 1.20}\n"),
        ("conflict.yml", "<<<<<<< a\na: 1\n=======\na: 2\n>>>>>>> b\n"),
        ("keys.yml", "on: 1\n? [a]\n: 1.10\n"),
        (
            "schema.json",
            "{\"properties\": {\"a.b\": {\"enum\": [true]}, \"c\": {}}, \"additionalProperties\": false}",
        ),
        ("own.yml", "a.b: ture\n"),
        ("path.yml", "a.c: 1\n"),
    ]);
    for (arguments, expected) in [
        (
            vec!["lint", "twins.yml"],
            vec!["lost-zero a.v - -", "duplicate-key a - -", "lost-zero a.v - -"],
        ),
        (vec!["lint", "conflict.yml"], vec!["syntax - - -"]),
        (vec!["lint", "keys.yml"], vec!["boolean-word on - -", "lost-zero - - -"]),
        (
            vec!["validate", "own.yml", "--schema", "schema.json"],
            vec!["wrong-value \"a.b\" true -"],
        ),
    ] {
        let found = findings(&place, &arguments);
        assert_eq!(found.iter().map(shown).collect::<Vec<_>>(), expected);
        assert!(found.iter().all(|finding| finding.get("changes").list().is_empty()));
    }
    for (input, command) in [("v: 1.10\n", "lint"), ("a: 1\n b: 2\n", "lint"), (SHOP, "validate")] {
        let ran = place.run_with(input, &[command, "-", "--format", "json"]);
        let found = read_json(&ran.output);
        assert!(!found.list().is_empty(), "{input}");
        assert!(!ran.output.contains("confq "), "{}", ran.output);
    }
}

#[test]
fn a_finding_shows_no_more_than_its_message() {
    let long = format!("a: {{{{ {} }}}}\n", "secret ".repeat(9));
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("play.yml", &long)]);
    let ran = place.run(&["validate", "compose.yml", "--format", "json"]);
    assert!(
        ran.output.contains("\"meant\": \"data\"") && !ran.output.contains("secret"),
        "{}",
        ran.output
    );
    let ran = place.run(&["lint", "play.yml", "--format", "json"]);
    assert!(ran.output.contains("\"command\": null"), "{}", ran.output);
}
