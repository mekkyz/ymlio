//! What an editor shows while somebody types, seen by a small editor that shares no code with confq.
#![allow(
    clippy::unwrap_used,
    clippy::string_slice,
    reason = "a wrong answer has to stop the test"
)]

#[cfg(test)]
mod editor;
#[cfg(test)]
mod workplace;

use editor::{Editor, Json, json, usual_capabilities};
use std::time::{Duration, Instant};
use workplace::Workplace;

const DEPLOYMENT: &str = "\
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  template:
    spec:
      containers:
        - name: web
";
const WORKFLOW: &str = ".github/workflows/w.yml";

const PIPELINE: &str = ".gitlab-ci.yml";
const DEPENDABOT: &str = ".github/dependabot.yml";

/// One editor for many texts.
struct Desk {
    editor: Editor,
    count: usize,
}

/// What an editor writes if somebody takes an offer.
struct Offer {
    label: String,
    detail: String,
    about: String,
    after: String,
}

impl Desk {
    fn new() -> Desk {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        editor.hello(usual_capabilities());
        Desk { editor, count: 0 }
    }

    /// The cursor is at the sign `¦`.
    fn ask(&mut self, method: &str, name: &str, text: &str) -> (Json, String) {
        let (before, behind) = text.split_once('¦').unwrap();
        self.count += 1;
        let uri = format!("file:///{}/{name}", self.count);
        let whole = format!("{before}{behind}");
        self.editor.open(&uri, "yaml", &whole);
        let line = before.matches('\n').count();
        let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
        let position = json!({"line": line, "character": character});
        let params = json!({"textDocument": {"uri": (uri.as_str())}, "position": position});
        (self.editor.request(method, params), whole)
    }

    fn offers(&mut self, name: &str, text: &str) -> Vec<Offer> {
        let (answer, whole) = self.ask("textDocument/completion", name, text);
        let offers = answer.get("result").list().iter().map(|offer| {
            let at = |edge: &str| {
                let get =
                    |part: &str| usize::try_from(offer.get(&format!("textEdit.range.{edge}.{part}")).number()).unwrap();
                let line = whole
                    .split_inclusive('\n')
                    .take(get("line"))
                    .map(str::len)
                    .sum::<usize>();
                line + get("character")
            };
            let mut after = whole.clone();
            after.replace_range(at("start")..at("end"), offer.get("textEdit.newText").text());
            Offer {
                label: offer.get("label").text().to_string(),
                detail: offer.get("detail").plain(),
                about: offer.get("documentation").plain(),
                after,
            }
        });
        offers.collect()
    }

    fn labels(&mut self, name: &str, text: &str) -> Vec<String> {
        self.offers(name, text).into_iter().map(|offer| offer.label).collect()
    }

    fn hover(&mut self, name: &str, text: &str) -> String {
        let (answer, _) = self.ask("textDocument/hover", name, text);
        answer.get("result.contents.value").plain()
    }

    fn bye(mut self) {
        self.editor.shutdown();
        assert_eq!(self.editor.exit(), (Some(0), String::new()));
    }
}

#[test]
fn the_keys_that_fit_are_offered_and_the_required_ones_first() {
    let mut desk = Desk::new();
    let spec = "apiVersion: apps/v1\nkind: Deployment\nspec:\n";
    let of_spec = desk.labels("d.yml", &format!("{spec}  ¦\n"));
    assert_eq!(of_spec.get(..3).unwrap(), ["selector", "template", "minReadySeconds"]);
    // half a word, and what is there already
    let replicas = desk.offers("d.yml", &format!("{spec}  selector: {{}}\n  rep¦\n  paused: true\n"));
    assert!(
        !replicas
            .iter()
            .any(|offer| offer.label == "paused" || offer.label == "selector")
    );
    let replicas = replicas.iter().find(|offer| offer.label == "replicas").unwrap();
    assert_eq!(replicas.detail, "a whole number");
    assert!(replicas.about.starts_with("replicas is the desired number of pods."));
    assert_eq!(
        replicas.after,
        format!("{spec}  selector: {{}}\n  replicas: \n  paused: true\n")
    );
    // a list has no blank behind its colon, and a name in front of a colon stays alone
    let ports = desk.offers("d.yml", &format!("{DEPLOYMENT}          p¦"));
    let ports = ports.iter().find(|offer| offer.label == "ports").unwrap();
    assert!(ports.after.ends_with("\n          ports:"), "{}", ports.after);
    let image = desk.offers("d.yml", &format!("{DEPLOYMENT}          im¦g: nginx\n"));
    let image = image.iter().find(|offer| offer.label == "image").unwrap();
    assert!(image.after.ends_with("\n          image: nginx\n"), "{}", image.after);
    for (name, text, wanted) in [
        ("d.yml", format!("{DEPLOYMENT}        - ¦\n"), "name"),
        (
            "d.yml",
            format!("{DEPLOYMENT}        - ¦\n          image: x\n"),
            "name",
        ),
        ("compose.yml", "services:\n  web:\n    ¦\n".into(), "image"),
        ("compose.yml", "services:\n  web: {ima¦}\n".into(), ""),
        ("compose.yml", "¦".into(), "services"),
        (WORKFLOW, "on: push\njobs:\n  a:\n    ¦".into(), "runs-on"),
        (WORKFLOW, "on:\n  ¦\n".into(), "pull_request"),
        (WORKFLOW, "on: push\njobs:\n  a:\n    steps:\n      - ¦".into(), "uses"),
        (
            "action.yml",
            "name: a\nruns:\n  using: composite\n  ¦\n".into(),
            "steps",
        ),
    ] {
        let labels = desk.labels(name, &text);
        assert!(
            wanted.is_empty() || labels.iter().any(|label| label == wanted),
            "{text}: {labels:?}"
        );
    }
    desk.bye();
}

#[test]
fn the_words_of_a_value_are_offered() {
    let mut desk = Desk::new();
    let volume = "apiVersion: v1\nkind: PersistentVolumeClaim\nspec:\n  accessModes:";
    for (name, text, expected) in [
        (
            "d.yml",
            format!("{DEPLOYMENT}          imagePullPolicy: ¦\n"),
            "Always IfNotPresent Never",
        ),
        (
            "d.yml",
            format!("{DEPLOYMENT}          imagePullPolicy: If¦ # why\n"),
            "Always IfNotPresent Never",
        ),
        ("d.yml", format!("{DEPLOYMENT}          tty: ¦\n"), "true false"),
        (
            "d.yml",
            format!("{volume}\n    - ReadWriteOnce\n    - ¦\n"),
            "ReadOnlyMany ReadWriteMany ReadWriteOncePod",
        ),
        (
            "d.yml",
            format!("{volume} [ReadWriteOnce, Re¦\n"),
            "ReadOnlyMany ReadWriteMany ReadWriteOncePod",
        ),
        (
            "d.yml",
            "apiVersion: apps/v1\nkind: D¦\n".into(),
            "ControllerRevision DaemonSet Deployment ReplicaSet StatefulSet",
        ),
        (
            "compose.yml",
            "services:\n  a:\n    restart: ¦\n".into(),
            "no always on-failure unless-stopped",
        ),
        (
            WORKFLOW,
            "on: push\njobs:\n  a:\n    permissions:\n      contents: ¦\n".into(),
            "read write none",
        ),
    ] {
        assert_eq!(desk.labels(name, &text).join(" "), expected, "{text}");
    }
    let runners = desk.labels(WORKFLOW, "on: push\njobs:\n  a:\n    runs-on: ub¦\n");
    assert!(
        runners.iter().take(3).any(|runner| runner == "ubuntu-latest"),
        "{runners:?}"
    );
    // the word no gets quotes, but not a second pair
    for (text, expected) in [
        ("services:\n  a:\n    restart: n¦\n", "restart: \"no\"\n"),
        ("services:\n  a:\n    restart: 'n¦'\n", "restart: 'no'\n"),
    ] {
        let offers = desk.offers("compose.yml", text);
        let no = offers.iter().find(|offer| offer.label == "no").unwrap();
        assert!(no.after.ends_with(expected), "{}", no.after);
    }
    desk.bye();
}

#[test]
fn a_mistake_in_another_line_changes_nothing() {
    let mut desk = Desk::new();
    let start = "services:\n  db:\n    image: x\n  web:\n    ports: []\n    ¦\n  last:\n    image: y\n";
    let expected = desk.labels("compose.yml", start);
    assert!(expected.contains(&"image".into()) && !expected.contains(&"ports".into()));
    for (old, new) in [
        ("image: x", "image: \"x"),
        ("image: x", "image: [x"),
        ("image: x", "image"),
        ("image: x", "image: x: x"),
        ("image: y", "image: \"y"),
        ("last:", "last"),
        ("  web:", "  web"),
        ("  web:", " web:"),
    ] {
        let text = start.replace(old, new);
        assert_eq!(desk.labels("compose.yml", &text), expected, "{text}");
    }
    // without the key around it, nobody knows what belongs there
    for (old, new) in [("  web:", "  web: \"x"), ("services:", "services: [")] {
        let text = start.replace(old, new);
        assert!(desk.labels("compose.yml", &text).is_empty(), "{text}");
    }
    desk.bye();
}

#[test]
fn nothing_is_offered_where_nothing_is_certain() {
    let mut desk = Desk::new();
    let reference = "apiVersion: example.org/v1\nkind: Rollout\nspec:\n  ref:\n    apiVersion: apps/v1\n    kind: Deployment\n    ¦\n";
    for (name, text) in [
        ("d.yml", "spec:\n  ¦\n".to_string()),
        ("values.yaml", "services:\n  web:\n    ¦\n".into()),
        ("d.yml", reference.into()),
        ("d.yml", format!("{DEPLOYMENT}          # ima¦\n")),
        (
            "d.yml",
            format!("{DEPLOYMENT}          command: [sh, -c, |\n            ima¦\n"),
        ),
        (
            "d.yml",
            format!("{DEPLOYMENT}          args:\n            - |\n              ima¦\n"),
        ),
        ("d.yml", format!("{DEPLOYMENT}          image: ngi¦\n")),
        ("d.yml", format!("{DEPLOYMENT}          two words¦\n")),
        ("d.yml", format!("{DEPLOYMENT}         ¦\n")),
        (
            "d.yml",
            format!("# yaml-language-server: $schema=other.json\n{DEPLOYMENT}          ¦\n"),
        ),
        ("d.json", "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", ¦}".into()),
        ("compose.yml", "services:\n  a:\n    labels:\n      ¦\n".into()),
        ("compose.yml", "services:\n  a:\n    restart:¦\n".into()),
    ] {
        let labels = desk.labels(name, &text);
        assert!(labels.is_empty(), "{text}: {labels:?}");
    }
    desk.bye();
}

#[test]
fn a_template_of_helm_gets_only_what_is_certain() {
    let mut desk = Desk::new();
    let start = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: {{ .Release.Name }}\nspec:\n";
    let with_branch = format!("{start}  {{{{- if .Values.a }}}}\n  replicas: 1\n  {{{{- end }}}}\n  ¦\n");
    let labels = desk.labels("d.yaml", &with_branch);
    assert!(
        labels.contains(&"selector".into()) && !labels.contains(&"replicas".into()),
        "{labels:?}"
    );
    let include = |indent: usize| format!("{start}  {{{{- include \"spec\" . | nindent {indent} }}}}\n  ¦\n");
    assert!(desk.labels("d.yaml", &include(2)).is_empty());
    assert!(!desk.labels("d.yaml", &include(4)).is_empty());
    let open_kind = with_branch.replace("Deployment", "{{ .Values.kind }}");
    assert!(desk.labels("d.yaml", &open_kind).is_empty());
    assert!(
        desk.hover(
            "d.yaml",
            &with_branch.replace("replicas", "rep¦licas").replacen("¦\n", "\n", 1)
        )
        .starts_with("replicas: a whole")
    );
    desk.bye();
}

#[test]
fn what_not_everybody_has_is_not_offered() {
    let mut desk = Desk::new();
    let step = desk.labels(
        WORKFLOW,
        "on: push\njobs:\n  a:\n    steps:\n      - run: x\n        ¦\n",
    );
    assert!(
        step.contains(&"shell".into()) && !step.contains(&"background".into()),
        "{step:?}"
    );
    let event = desk.labels(WORKFLOW, "on:\n  pull_request:\n    ¦\n");
    assert_eq!(event, ["branches", "branches-ignore", "paths", "paths-ignore", "types"]);
    let pod = desk.labels("p.yml", "apiVersion: v1\nkind: Pod\nspec:\n  ¦\n");
    assert!(
        pod.contains(&"volumes".into()) && !pod.contains(&"workloadRef".into()),
        "{pod:?}"
    );
    desk.bye();
}

#[test]
fn validate_knows_every_key_that_is_offered() {
    let mut desk = Desk::new();
    let place = Workplace::new(&[]);
    std::fs::create_dir_all(place.path(".github/workflows")).unwrap();
    for (name, text) in [
        ("d.yml", format!("{DEPLOYMENT}          ¦\n")),
        ("compose.yml", "services:\n  web:\n    ¦\n".into()),
        (
            WORKFLOW,
            "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n      - ¦\n".into(),
        ),
    ] {
        let offers = desk.offers(name, &text);
        assert!(offers.len() > 9, "{name}");
        for offer in offers.iter().step_by(5) {
            place.write(name, &offer.after);
            let ran = place.run(&["validate", name]);
            assert!(!ran.output.contains("unknown-key"), "{}\n{}", offer.after, ran.output);
        }
    }
    desk.bye();
}

#[test]
fn blanks_at_the_start_of_a_line_ask_for_nothing() {
    let mut desk = Desk::new();
    let mut count = |text: &str| {
        desk.count += 1;
        let uri = format!("file:///{}/compose.yml", desk.count);
        desk.editor.open(&uri, "yaml", text);
        let (line, last) = (text.matches('\n').count(), text.rsplit('\n').next().unwrap().len());
        let params = json!({
            "textDocument": {"uri": (uri.as_str())},
            "position": {"line": line, "character": last},
            "context": {"triggerKind": 2, "triggerCharacter": " "}
        });
        desk.editor
            .request("textDocument/completion", params)
            .get("result")
            .list()
            .len()
    };
    assert_eq!(count("services:\n  a:\n    "), 0);
    assert_eq!(count("services:\n  a:\n    restart: "), 4);
    desk.bye();
}

#[test]
fn a_large_text_has_its_answer_quickly() {
    let mut desk = Desk::new();
    let services: String = (0..10_000)
        .map(|number| format!("  s{number}:\n    image: x\n"))
        .collect();
    let text = format!("services:\n{services}  last:\n    ¦\n");
    let start = Instant::now();
    assert!(desk.labels("compose.yml", &text).contains(&"image".into()));
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    desk.bye();
}

#[test]
fn hover_says_what_the_schema_says() {
    let mut desk = Desk::new();
    let policy = desk.hover("d.yml", &format!("{DEPLOYMENT}          imagePull¦Policy: Always\n"));
    let start = "imagePullPolicy: a text\nimagePullPolicy is the image pull policy. One of Always, Never, IfNotPresent.\n\
                 Possible values: Always, IfNotPresent, Never\n\nspec.template.spec.containers[0].imagePullPolicy: Always\n";
    assert!(policy.starts_with(start), "{policy}");
    let jobs = desk.hover(WORKFLOW, "on: push\njo¦bs: {}\n");
    assert!(jobs.starts_with("jobs: a map, required\n"), "{jobs}");
    let runner = desk.hover(WORKFLOW, "on: push\njobs:\n  a:\n    runs-on: ubu¦ntu-latest\n");
    assert!(runner.contains(" and ") && runner.contains(" more\n"), "{runner}");
    assert!(desk.hover("d.yml", "jo¦bs: {}\n").starts_with("jobs\n"));
    desk.bye();
}

#[test]
fn names_of_the_file_are_offered() {
    let mut desk = Desk::new();
    let jobs = "on: push\njobs:\n  build:\n    runs-on: x\n  lint:\n    runs-on: x\n  test:\n    needs:";
    let shop = |used: &str| {
        format!(
            "services:\n  web:\n    {used}\n  db:\n    image: x\nnetworks:\n  back:\nvolumes:\n  data:\nsecrets:\n  key:\n    file: x\n"
        )
    };
    let pod = |used: &str| {
        format!("{DEPLOYMENT}          {used}\n      volumes:\n        - name: data\n          emptyDir: {{}}\n")
    };
    for (name, text, expected) in [
        (WORKFLOW, format!("{jobs} ¦\n"), "build lint"),
        (WORKFLOW, format!("{jobs} [build, l¦\n"), "lint"),
        (WORKFLOW, format!("{jobs}\n      - build\n      - ¦\n"), "lint"),
        ("compose.yml", shop("depends_on: [¦]"), "db"),
        ("compose.yml", shop("depends_on:\n      ¦"), "db"),
        ("compose.yml", shop("networks:\n      - b¦"), "back default"),
        ("compose.yml", shop("secrets: [k¦]"), "key"),
        ("d.yml", pod("volumeMounts:\n            - name: ¦"), "data"),
    ] {
        assert_eq!(desk.labels(name, &text).join(" "), expected, "{text}");
    }
    // an item can be the name of a volume, or a map with these keys
    let volumes = desk.labels("compose.yml", &shop("volumes:\n      - d¦"));
    assert_eq!(volumes.get(..2).unwrap(), ["data", "type"]);
    let service = "---\napiVersion: v1\nkind: Service\nspec:\n  selector:\n    ¦\n";
    let labels = DEPLOYMENT.replace(
        "    spec:\n",
        "    metadata:\n      labels:\n        app: web\n    spec:\n",
    );
    let label = desk.offers("d.yml", &format!("{labels}{service}"));
    assert_eq!(label.first().map(|label| label.label.as_str()), Some("app"));
    assert_eq!(
        desk.labels("d.yml", &format!("{labels}{}", service.replace('¦', "app: ¦"))),
        ["web"]
    );
    desk.bye();
}

#[test]
fn the_keys_of_gitlab_helm_and_dependabot_are_offered() {
    let mut desk = Desk::new();
    let updates = "version: 2\nupdates:\n  - directory: /\n    ";
    for (name, text, wanted) in [
        (PIPELINE, "a:\n  ¦\n".to_string(), "before_script"),
        (PIPELINE, ".a:\n  script: [a]\n  ¦\n".to_string(), "artifacts"),
        (PIPELINE, "a:\n  rules:\n    - when: ¦\n".to_string(), "on_success"),
        (
            PIPELINE,
            "stages: [one, two]\na: {script: a}\nb:\n  stage: ¦\n".to_string(),
            "two",
        ),
        (PIPELINE, "a: {script: a}\nb:\n  needs: [¦\n".to_string(), "a"),
        ("Chart.yaml", "name: a\n¦\n".to_string(), "appVersion"),
        (
            "kustomization.yaml",
            "images:\n  - name: a\n    ¦\n".to_string(),
            "newTag",
        ),
        ("kustomization.yaml", "sortOptions:\n  order: ¦\n".to_string(), "legacy"),
        (DEPENDABOT, format!("{updates}¦\n"), "schedule"),
        (DEPENDABOT, format!("{updates}package-ecosystem: ¦\n"), "github-actions"),
    ] {
        let labels = desk.labels(name, &text);
        assert!(labels.iter().any(|label| label == wanted), "{text}: {labels:?}");
    }
    let old = desk.labels(DEPENDABOT, &format!("{updates}¦\n"));
    assert!(!old.iter().any(|label| label == "reviewers"), "{old:?}");
    let about = desk.hover(PIPELINE, "a:\n  inter¦ruptible: true\n");
    assert!(about.contains("Interruptible is used to indicate"), "{about}");
    desk.bye();
}
