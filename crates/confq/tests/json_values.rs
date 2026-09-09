//! `--format json` for `get` and `paths`, and how quick they are for large files.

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
        run(&["get", "bad/b.yml", path]).says(2, &[twice]);
        run(&["get", "bad/c.yml", path]).says(2, &["bad/c.yml"]);
    }
    place.write("bad/f.yaml", "x: &x {b: secret, b: secret}\ny: *x\n");
    run(&["paths", "bad/f.yaml"]).says(2, &["bad/f.yaml: the key \"b\" appears twice"]);
    let ran = run(&["get", "bad", "x"]);
    ran.says(2, &[twice, "bad/c.yml", "bad/d.yml: the anchor x contains itself"]);
    ran.says(
        2,
        &["note: 2 tags such as !Ref are left out in data, because JSON has none"],
    );
    assert!(!ran.messages.contains("secret"), "{}", ran.messages);
    assert_eq!(entries(&ran.output), ["bad/a.yml:1 x = map", "bad/e.yml:1 x = !A"]);
    run(&["get", "--path", "compose.yml", "services"]).says(2, &["--path is not needed with --format json"]);
    place
        .run(&["get", "compose.yml", "services", "--format", "jsn"])
        .expect(
            2,
            "",
            &[
                "--format is text or json, not \"jsn\"",
                "did you mean confq get compose.yml services --format json",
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

#[test]
fn an_outline_has_the_number_of_entries() {
    let text = "a: {}\nb: &x\n  - 1\n  - {c: 2, d: {e: 3}}\nf: *x\ng: {h: {i: 1}}\n";
    let place = Workplace::new(&[("f.yml", text), ("k/f.yml", text)]);
    for (arguments, expected) in [
        (
            vec!["f.yml", "--depth", "1"],
            "a\t{}\nb\t[2 items]\nf\t*x\ng\t{1 key}\n",
        ),
        (vec!["f.yml", "b", "--depth", "1"], "b[0]\t1\nb[1]\t{2 keys}\n"),
        (vec!["f.yml", "g[*]", "--depth=1"], "g.h.i\t1\n"),
        (
            vec!["k", "[*]", "--depth", "1"],
            "k/f.yml:1\ta\t{}\nk/f.yml:3\tb[0]\t1\nk/f.yml:4\tb[1]\t{2 keys}\nk/f.yml:5\tf\t*x\nk/f.yml:6\tg.h\t{1 key}\n",
        ),
    ] {
        place
            .run(&[&["paths"], &arguments[..]].concat())
            .expect(0, expected, &[]);
    }
    let all = place.run(&["paths", "f.yml"]).output;
    assert_eq!(place.run(&["paths", "f.yml", "--depth", "9"]).output, all);
    let json = place
        .run(&["paths", "f.yml", "--depth", "1", "--format", "json"])
        .output;
    let ends = ["\"data\": {}}", "\"entries\": 2}", "\"entries\": 2}", "\"entries\": 1}"];
    let lines = json.lines().filter(|line| line.contains("path")).zip(ends);
    for (line, end) in lines {
        assert!(line.trim_end_matches(',').ends_with(end), "{line}");
    }
    assert_eq!(read_json(&json).list().len(), 4);
    for wrong in ["0", "-1", "two"] {
        let ran = place.run(&["paths", "f.yml", "--depth", wrong]);
        ran.expect(2, "", &["--depth is a number from 1"]);
    }
}

#[test]
fn every_form_of_paths_can_print_json() {
    let place = place();
    let web = [
        "compose.yml:4 services.web.image = nginx:1.27",
        "compose.yml:5 services.web.labels = map",
        "compose.yml:6 services.web.ports[0] = 80",
        "compose.yml:6 services.web.ports[1] = 443",
    ];
    let [image, _, port, _] = web;
    let front = "compose.yml:1 x-web.tier = front";
    let db = "compose.yml:9 services.db.image = postgres:17";
    let service = [
        "k8s/shop.yml:5 [Service/web] kind = Service",
        "k8s/shop.yml:6 [Service/web] metadata.name = web",
    ];
    let shop = "k8s/shop.yml:3 [Deployment/web] spec.image = nginx:1.27";
    let values = "k8s/values.yaml:1 image = postgres:17";
    for (arguments, expected) in [
        (vec!["compose.yml"], [&[front], &web[..], &[db]].concat()),
        (vec!["compose.yml", "services.web"], web.to_vec()),
        (vec!["compose.yml", "/services/web"], web.to_vec()),
        (vec!["compose.yml", "services.web.image"], vec![image]),
        (vec!["compose.yml:6:13"], vec![port]),
        (vec!["compose.yml", "services[*].image"], vec![image, db]),
        (vec!["compose.yml", "[**].image"], vec![image, db]),
        (
            vec!["compose.yml", "services[*]", "--where", "services[*].ports"],
            web.to_vec(),
        ),
        (
            vec!["compose.yml", "services[*]", "--without", "services[*].ports"],
            vec![db],
        ),
        (vec!["compose.yml", "services[*].none"], vec![]),
        (vec!["k8s", "[**].image"], vec![shop, values]),
        (vec!["k8s/*.yaml"], vec![values]),
        (vec!["k8s/shop.yml", "--document", "Service/web"], service.to_vec()),
        (vec!["k8s/shop.yml", "--where", "kind=Service"], service.to_vec()),
    ] {
        let ran = place.run(&[&["paths"], &arguments[..], &["--format", "json"]].concat());
        assert_eq!(ran.code, 0, "{arguments:?}: {}", ran.messages);
        assert_eq!(entries(&ran.output), expected, "{arguments:?}");
    }
    assert_eq!(
        entries(&place.run(&["paths", "k8s", "--format", "json"]).output).len(),
        6
    );
    let ran = place.run_with("a: 1\n", &["paths", "-", "--format=json"]);
    assert_eq!(entries(&ran.output), ["standard input:1 a = 1"]);
    place.write("empty.yml", "");
    place
        .run(&["paths", "empty.yml", "--format", "json"])
        .expect(0, "[]\n", &[]);
}

#[test]
fn paths_and_get_have_the_same_entry() {
    let text = "a: &a\n  one\nb: *a\nc: {<<: {x: 1}, d: *a, \"e.f\": [1.10, [], {}]}\ng:\n  - |\n    two\n  - - ~\n    - !Ref h\ni: &i\n  {j: k}\n\
                l: *i\nm: {{ name }}\nn: {spec: {spec: {o: 1}}}\n";
    let place = Workplace::new(&[("k8s/a.yml", text)]);
    let printed = place.run(&["paths", "k8s/a.yml", "--format", "json"]).output;
    let printed = read_json(&printed);
    for entry in printed.list() {
        let path = entry.get("path").text();
        let ran = place.run(&["get", "k8s/a.yml", path, "--format", "json"]);
        assert_eq!(
            read_json(&ran.output).list(),
            std::slice::from_ref(entry),
            "{path}: {}",
            ran.messages
        );
    }
    // the text has the same places and lines, except for {{ name }}
    let lines = place.run(&["paths", "k8s"]).output;
    let lines: Vec<_> = lines
        .lines()
        .map(|line| line.rsplit_once('\t').unwrap().0.replace(".\"{ name }\"", ""))
        .collect();
    let place_of = |entry: &Json| {
        let line = entry.get("line").number();
        format!("{}:{line}\t{}", entry.get("file").text(), entry.get("path").text())
    };
    assert_eq!(printed.list().iter().map(place_of).collect::<Vec<_>>(), lines);
    let twice = place.run(&["paths", "k8s", "[**].spec", "--format", "json"]);
    assert_eq!(entries(&twice.output), ["k8s/a.yml:14 n.spec.spec.o = 1"]);
}

#[test]
fn paths_with_json_shows_the_actions_of_a_template() {
    let chart = "{{- if .x }}\na: {{ .Values.a }}\n{{- end }}\nb: &b {c: {{ .c }}}\nd: *b\nk: []\n{{ .l }}\ne: &e\n  f: 1\n  {{- if .g }}\n  g: secret\n  {{- end }}\n";
    let place = Workplace::new(&[("a.yaml", chart), ("b.yaml", &format!("{chart}h: *e\n"))]);
    let ran = place.run(&["paths", "a.yaml", "--format", "json"]);
    let expected = [
        "a.yaml:2 a = {{ .Values.a }}",
        "a.yaml:4 b.c = {{ .c }}",
        "a.yaml:5 d = map",
        "a.yaml:6 k = seq",
        "a.yaml:9 e.f = 1",
        "a.yaml:11 e.g = secret",
    ];
    assert_eq!(entries(&ran.output), expected);
    let ran = place.run(&["paths", "b.yaml", "--format", "json"]);
    ran.says(
        2,
        &["b.yaml: h: the template action {{- if .g }} on line 10 belongs to this value"],
    );
    assert!(!ran.messages.contains("secret"), "{}", ran.messages);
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
    for (command, file, path, count) in [
        ("get", "keys.yml", "[*]", 40_000),
        ("get", "documents.yml", "[**].name", 5_000),
        ("get", "line.yml", "[*]", 40_000),
        ("paths", "keys.yml", "", 40_000),
        ("paths", "documents.yml", "[*]", 10_000),
        ("paths", "line.yml", "", 40_000),
    ] {
        let start = Instant::now();
        let ran = place.run(&[command, file, path, "--format", "json"]);
        assert_eq!(ran.output.lines().count(), count + 2, "{}", ran.messages);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{file}: {:?}",
            start.elapsed()
        );
    }
}
