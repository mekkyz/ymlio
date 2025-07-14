//! `--format json` for `set`, `delete` and `patch`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;
use workplace::json::{Json, read_json};

const COMPOSE: &str =
    "# the shop\nservices:\n  web:\n    image: nginx:1.27 # page\n    ports: [80, 81]\n  db:\n    image: postgres:17\n";
const SHOP: &str =
    "kind: Deployment\nmetadata: {name: web}\nspec: {replicas: 1}\n---\nkind: Service\nmetadata: {name: web}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("shared.yml", "a: &x one\nb: *x\n"),
        ("k8s/shop.yml", SHOP),
        ("k8s/helm.yml", "{{- if .x }}\nspec: {replicas: 1}\n{{- end }}\n"),
        (
            "patch.yml",
            "- {op: move, from: /services/db, path: /services/pg}\n- {op: replace, path: /services/web/image, value: x}\n",
        ),
    ])
}

/// Each entry as `FILE [DOCUMENT] PATH CHANGE OLD-LINE>NEW-LINE`, and the values behind it if there are some.
fn changes(report: &Json) -> Vec<String> {
    let entry = |entry: &Json| {
        let Json::Map(fields) = entry else {
            return format!("{entry:?} is no map");
        };
        let field = |name: &str| match fields.iter().find(|(key, _)| key == name) {
            Some((_, Json::Text(text) | Json::Number(text))) => text.clone(),
            _ => "-".into(),
        };
        let shown = format!(
            "{} [{}] {} {} {}>{}",
            field("file"),
            field("document"),
            field("path"),
            field("change"),
            field("old_line"),
            field("new_line")
        );
        match (field("old"), field("new")) {
            (old, new) if old == "-" && new == "-" => shown,
            (old, new) => format!("{shown} {old} {new}"),
        }
    };
    report.get("changes").list().iter().map(entry).collect()
}

#[test]
fn the_list_has_every_change_and_values_only_in_a_dry_run() {
    for (arguments, expected, values) in [
        (
            vec![
                "set",
                "compose.yml",
                "/services/web/image",
                "nginx:1.29",
                "services.web.ports[+]",
                "82",
                "services[*].restart",
                "always",
            ],
            vec![
                "compose.yml [-] services.web.image changed 4>4",
                "compose.yml [-] services.web.ports[2] added ->5",
                "compose.yml [-] services.web.restart added ->6",
                "compose.yml [-] services.db.restart added ->9",
            ],
            vec![" nginx:1.27 nginx:1.29", " - 82", " - always", " - always"],
        ),
        (
            vec!["set", "shared.yml", "a", "two", "b", "three"],
            vec!["shared.yml [-] a changed 1>1", "shared.yml [-] b changed 2>2"],
            vec![" one two", " one three"],
        ),
        (
            vec!["delete", "compose.yml", "services.web.ports[0]", "services.db"],
            vec![
                "compose.yml [-] services.web.ports[0] removed 5>-",
                "compose.yml [-] services.db removed 6>-",
            ],
            vec![" 80 -", " image: postgres:17\n -"],
        ),
        (
            vec!["set", "k8s", "spec.replicas", "3", "--where", "kind=Deployment"],
            vec!["k8s/shop.yml [Deployment/web] spec.replicas changed 3>3"],
            vec![" 1 3"],
        ),
        (
            vec!["patch", "compose.yml", "patch.yml"],
            vec![
                "compose.yml [-] /services/db removed ->-",
                "compose.yml [-] /services/pg added ->-",
                "compose.yml [-] /services/web/image changed ->-",
            ],
            vec!["", "", ""],
        ),
    ] {
        let (place, without_json) = (place(), place());
        let json = [&arguments[..], &["--format", "json"]].concat();
        let trial = place.run(&[&json[..], &["--dry-run"]].concat());
        trial.says(0, &[]);
        let expected_values = expected.iter().zip(values);
        let expected_values: Vec<_> = expected_values.map(|(one, end)| format!("{one}{end}")).collect();
        assert_eq!(changes(&read_json(&trial.output)), expected_values, "{arguments:?}");
        assert_eq!(read_json(&trial.output).get("written"), &Json::Boolean(false));
        assert_eq!(place.all(), without_json.all());
        let ran = place.run(&json);
        ran.says(0, &[]);
        assert_eq!(changes(&read_json(&ran.output)), expected, "{arguments:?}");
        assert_eq!(read_json(&ran.output).get("written"), &Json::Boolean(true));
        without_json.run(&arguments).says(0, &[]);
        assert_eq!(place.all(), without_json.all(), "{arguments:?}");
    }
}

#[test]
fn nothing_to_change_and_a_failure_are_not_the_same() {
    let place = place();
    for arguments in [
        vec!["set", "compose.yml", "services.web.image", "nginx:1.27"],
        vec!["delete", "compose.yml", "services[*].restart"],
    ] {
        let ran = place.run(&[&arguments[..], &["--format", "json"]].concat());
        let nothing = "{\n  \"written\": false,\n  \"changes\": [],\n  \"skipped\": []\n}\n";
        ran.expect(0, nothing, &[]);
    }
    place.write("same.yml", "[{op: replace, path: /b, value: 1}]\n");
    place.write("b.yml", "b: 1\n");
    let same = place.run(&["patch", "b.yml", "same.yml", "--format", "json"]);
    assert_eq!(read_json(&same.output).get("written"), &Json::Boolean(false));
    let before = place.all();
    for (arguments, message) in [
        (
            vec!["set", "compose.yml", "services.web.iamge", "x"],
            "looks like a typo of image",
        ),
        (vec!["set", "-", "a", "1"], "--format json needs --dry-run"),
        (
            vec!["set", "compose.yml", "services.web.image", "x", "--format", "yaml"],
            "--format is text or json",
        ),
    ] {
        let format: &[&str] = if arguments.contains(&"--format") {
            &[]
        } else {
            &["--format", "json"]
        };
        let ran = place.run(&[&arguments[..], format].concat());
        ran.says(2, &[message]);
        if !arguments.contains(&"yaml") {
            let errors = read_json(&ran.output);
            assert!(errors.get("errors").list()[0].get("message").text().contains(message));
        }
    }
    assert_eq!(place.all(), before);
}

#[cfg(unix)]
#[test]
fn files_that_are_left_out_have_a_reason() {
    let place = place();
    std::os::unix::fs::symlink("shop.yml", place.path("k8s/link.yml")).unwrap();
    std::os::unix::fs::symlink("shop.yml", place.path("k8s/readme")).unwrap();
    let ran = place.run(&["delete", "k8s", "spec.replicas", "--format", "json"]);
    ran.says(0, &["k8s/helm.yml is a template"]);
    let report = read_json(&ran.output);
    let skipped = report.get("skipped").list().iter();
    let skipped: Vec<_> = skipped
        .map(|file| (file.get("file").text(), file.get("reason").text()))
        .collect();
    assert_eq!(skipped, [("k8s/link.yml", "link"), ("k8s/helm.yml", "template")]);
}

#[cfg(unix)]
#[test]
fn the_command_of_an_error_can_be_run_as_it_is() {
    let command_of = |place: &Workplace, arguments: &[&str]| {
        let ran = place.run(&[arguments, &["--format", "json"]].concat());
        ran.says(2, &["error: "]);
        let errors = read_json(&ran.output);
        errors.get("errors").list()[0].get("command").clone()
    };
    for arguments in [
        vec!["set", "k8s/shop.yml", "spec.paused", "it's \"on\" $HOME"],
        vec!["set", "k8s", "metadata.team", "a b", "--where", "kind=Service"],
        vec!["set", "compose.yml", "services.*.image", "x"],
        vec!["set", "compose.yml", "services[image=postgres:17].image", "x"],
        vec!["set", "compose.yml", "services.web.iamge", "x"],
        vec!["set", "compose.yml", "services.web.image=x y"],
        vec!["delete", "p.json", "types[\"@types/node\"]"],
        vec!["get", "compose.yml", ".services[].image"],
        vec!["get", "compose.yml", "services.web.ports[-1]"],
    ] {
        let place = place();
        place.write("p.json", "{\"types\": {\"@types/node\": \"1\"}}\n");
        let command = command_of(&place, &arguments);
        let command = command.text();
        let rest = command.strip_prefix("ymlio ").unwrap();
        let program = env!("CARGO_BIN_EXE_ymlio");
        let ran = std::process::Command::new("sh")
            .args(["-c", &format!("'{program}' {rest}")])
            .current_dir(place.path(""))
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    for arguments in [
        vec!["set", "k8s/shop.yml", "metadata.name", "x"],
        vec!["set", "k8s", "spec.x", "1", "--create"],
        vec!["get", "nothing.yml", "a"],
    ] {
        assert_eq!(command_of(&place(), &arguments), Json::Null, "{arguments:?}");
    }
}

#[test]
fn errors_of_other_commands_and_after_a_list_stay_on_standard_error() {
    let place = place();
    place.write("k8s/bad.yml", "a: [1\n");
    let lint = place.run(&["lint", "nothing.yml", "--format", "json"]);
    assert!(!lint.output.contains("errors"), "{}", lint.output);
    let get = place.run(&["get", "k8s", "kind", "--format", "json"]);
    get.says(2, &["bad.yml:1: "]);
    assert_eq!(read_json(&get.output).list().len(), 2);
}
