//! `--format json` for `get`, and large files for `get` and `paths`.

#[cfg(test)]
mod workplace;

use std::time::{Duration, Instant};
use workplace::Workplace;
use workplace::json::{Json, read_json};

const COMPOSE: &str = "x-web: &web {tier: front}\nservices:\n  web:\n    image: nginx:1.27\n    labels: *web\n    ports: [80, 443]\n  \
                       db:\n    image:\n      postgres:17\n";
const SHOP: &str =
    "kind: Deployment\nmetadata: {name: web}\nspec: {image: nginx:1.27}\n---\nkind: Service\nmetadata: {name: web}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("k8s/shop.yml", SHOP),
        ("k8s/values.yaml", "image: postgres:17\n"),
    ])
}

/// Each entry as `FILE:LINE [DOCUMENT] PATH = VALUE`, or its type in place of the value.
fn entries(json: &str) -> Vec<String> {
    let entry = |entry: &Json| {
        let line = entry.get("line").number();
        let document = match entry.get("document") {
            Json::Text(name) => format!(" [{name}]"),
            _ => String::new(),
        };
        let value = match entry.get("value") {
            Json::Text(value) => value.clone(),
            _ => entry.get("type").text().to_string(),
        };
        format!(
            "{}:{line}{document} {} = {value}",
            entry.get("file").text(),
            entry.get("path").text()
        )
    };
    read_json(json).list().iter().map(entry).collect()
}

#[test]
fn each_value_is_one_line_with_all_fields() {
    let place = place();
    place
        .run(&["get", "compose.yml", "services.*", "--format", "json"])
        .says(2, &[]);
    place.run(&["get", "compose.yml", "services[*]", "--format", "json"]).expect(
        0,
        "[\n  {\"file\": \"compose.yml\", \"document\": null, \"path\": \"services.web\", \"line\": 3, \"type\": \"map\", \
         \"value\": null, \"data\": {\"image\": \"nginx:1.27\", \"labels\": {\"tier\": \"front\"}, \"ports\": [80, 443]}},\n  \
         {\"file\": \"compose.yml\", \"document\": null, \"path\": \"services.db\", \"line\": 7, \"type\": \"map\", \
         \"value\": null, \"data\": {\"image\": \"postgres:17\"}}\n]\n",
        &[],
    );
}

#[test]
fn every_form_of_get_can_print_json() {
    let place = place();
    let web = "compose.yml:4 services.web.image = nginx:1.27";
    let db = "compose.yml:9 services.db.image = postgres:17";
    let shop = "k8s/shop.yml:3 [Deployment/web] spec.image = nginx:1.27";
    for (arguments, expected) in [
        (vec!["compose.yml", "services.web.image"], vec![web]),
        (vec!["compose.yml", "/services/web/image"], vec![web]),
        (
            vec!["compose.yml", "/services/web/ports/1"],
            vec!["compose.yml:6 services.web.ports[1] = 443"],
        ),
        (vec!["compose.yml:9"], vec![db]),
        (
            vec!["compose.yml:6:13"],
            vec!["compose.yml:6 services.web.ports[0] = 80"],
        ),
        (vec!["compose.yml", "services[*].image"], vec![web, db]),
        (vec!["compose.yml", "[**].image"], vec![web, db]),
        (
            vec!["compose.yml", "services[*].image", "--where", "services[*].ports"],
            vec![web],
        ),
        (
            vec!["compose.yml", "services[*].image", "--without", "services[*].ports"],
            vec![db],
        ),
        (vec!["compose.yml", "services[*].none"], vec![]),
        // a map or a list is where its key is
        (
            vec!["compose.yml", "services.db"],
            vec!["compose.yml:7 services.db = map"],
        ),
        (vec!["compose.yml", ""], vec!["compose.yml:1  = map"]),
        // an alias is where it stands, and not its anchor
        (
            vec!["compose.yml", "services.web.labels"],
            vec!["compose.yml:5 services.web.labels = map"],
        ),
        (
            vec!["k8s", "[**].image"],
            vec![shop, "k8s/values.yaml:1 image = postgres:17"],
        ),
        (vec!["k8s/*.yml", "spec.image"], vec![shop]),
        (
            vec!["k8s/shop.yml", "kind", "--document", "2"],
            vec!["k8s/shop.yml:5 [Service/web] kind = Service"],
        ),
        (
            vec!["k8s/shop.yml", "spec.image", "--where", "kind=Deployment"],
            vec![shop],
        ),
    ] {
        let mut all = vec!["get"];
        all.extend(&arguments);
        all.extend(["--format", "json"]);
        let ran = place.run(&all);
        assert_eq!(ran.code, 0, "{arguments:?}: {}", ran.messages);
        assert_eq!(entries(&ran.output), expected, "{arguments:?}");
    }
    let ran = place.run_with("a: 1\n", &["get", "-", "a", "--format=json"]);
    assert_eq!(entries(&ran.output), ["standard input:1 a = 1"]);
    place
        .run(&["get", "compose.yml", "services[*].none", "--format", "json"])
        .expect(0, "[]\n", &["compose.yml: nothing found, 2 entries looked at"]);
}

#[test]
fn a_file_that_json_cannot_hold_gives_an_error() {
    let place = place();
    place.write("bad/a.yml", "x: {b: secret}\n");
    place.write("bad/b.yml", "x: {b: secret, b: secret}\n");
    place.write("bad/c.yml", "x: [\n");
    place.write("bad/d.yml", "x: &x [secret, *x]\n");
    place.write("bad/e.yml", "x: !A {b: !Ref c, d: !Ref e}\n");
    let twice = "bad/b.yml: the key \"b\" appears twice, on line 1 and on line 1";
    let json = ["--format", "json"];
    let run = |arguments: &[&str]| place.run(&[arguments, &json].concat());
    for path in ["x", "[*]"] {
        run(&["get", "bad/b.yml", path]).expect(2, "", &[twice]);
        run(&["get", "bad/c.yml", path]).expect(2, "", &["bad/c.yml"]);
    }
    let ran = run(&["get", "bad", "x"]);
    ran.says(2, &[twice, "bad/c.yml", "bad/d.yml: the anchor x contains itself"]);
    ran.says(
        2,
        &["note: 2 tags such as !Ref are left out in data, because JSON has none"],
    );
    assert!(!ran.messages.contains("secret"), "{}", ran.messages);
    assert_eq!(entries(&ran.output), ["bad/a.yml:1 x = map", "bad/e.yml:1 x = !A"]);
    run(&["get", "--path", "compose.yml", "services"]).expect(2, "", &["--path is not needed with --format json"]);
    place
        .run(&["get", "compose.yml", "services", "--format", "jsn"])
        .expect(
            2,
            "",
            &[
                "--format is text or json, not \"jsn\"",
                "did you mean ymlio get compose.yml services --format json",
            ],
        );
}

#[test]
fn get_refuses_the_same_values_of_a_template_as_without_json() {
    let chart = "{{- if .x }}\na: {{ .Values.a }}\nb: 1\nc:\n  {{- toYaml .y | nindent 2 }}\n{{- end }}\nd: {e: 2}\nf:\n  - g: [1]\n    h: {}\n    \
                 {{- toYaml .h | nindent 4 }}\n";
    let place = Workplace::new(&[("a.yaml", chart), ("site.yml", "a: {{ name }}\n")]);
    for path in ["a", "c", "", "b", "d", "d.e", "f", "f[0]", "f[0].g", "f[0].h"] {
        let [text, json] = [vec![], vec!["--format", "json"]].map(|flags| {
            let mut all = vec!["get", "a.yaml", path];
            all.extend(flags);
            place.run(&all)
        });
        assert_eq!((text.code, &text.messages), (json.code, &json.messages), "{path:?}");
    }
    // Ansible needs quotes there, and YAML alone reads it as a map in a map
    let ran = place.run(&["get", "site.yml", "a", "--format", "json"]);
    assert_eq!(entries(&ran.output), ["site.yml:1 a = {{ name }}"]);
}

/// 40,000 keys below each other, the same on one line, and 5,000 documents.
fn large_files() -> Workplace {
    let keys: String = (0..40_000).map(|number| format!("k{number}: {number}\n")).collect();
    let documents: String = (0..5_000)
        .map(|number| format!("---\nkind: A\nmetadata: {{name: n{number}}}\n"))
        .collect();
    let line = format!("{{{}}}\n", keys.trim_end().replace('\n', ", "));
    Workplace::new(&[("keys.yml", &keys), ("documents.yml", &documents), ("line.yml", &line)])
}

#[test]
fn paths_is_quick_for_a_large_file_on_one_line() {
    let place = large_files();
    let start = Instant::now();
    let ran = place.run(&["paths", "line.yml"]);
    assert_eq!(ran.output.lines().count(), 40_000, "{}", ran.messages);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn json_is_quick_for_a_large_file() {
    let place = large_files();
    for (file, path, count) in [
        ("keys.yml", "[*]", 40_000),
        ("documents.yml", "[**].name", 5_000),
        ("line.yml", "[*]", 40_000),
    ] {
        let start = Instant::now();
        let ran = place.run(&["get", file, path, "--format", "json"]);
        assert_eq!(ran.output.lines().count(), count + 2, "{}", ran.messages);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{file}: {:?}",
            start.elapsed()
        );
    }
}
