//! Names that a file gives in one place and uses in another one.
#![allow(clippy::unwrap_used, reason = "a text of a test that cannot be read has to stop it")]

use confq_core::lint::Finding;
use confq_core::schema::{Kinds, Program, Role, Rule, names_at, unknown_names};
use confq_core::{NodeId, Tree, parse};
use std::time::{Duration, Instant};

fn shown(findings: &[Finding<Rule>]) -> String {
    let lines = findings.iter().map(|finding| {
        assert_eq!(finding.rule, Rule::UnknownName);
        format!("{} {} {}\n", finding.place.line, finding.message, finding.fix)
    });
    lines.collect()
}

fn found(text: &str, program: Program) -> String {
    let tree = parse(text);
    assert!(tree.problems().is_empty(), "{text}");
    shown(&unknown_names(&tree, program, true))
}

/// The key or the value with the text `HERE`.
fn here(tree: &Tree) -> NodeId {
    let root = tree.documents().last().unwrap().root.unwrap();
    tree.below(root).find(|id| tree.value(*id) == "HERE").unwrap()
}

fn offered(text: &str, program: Program) -> String {
    let tree = parse(text);
    names_at(&tree, here(&tree), program).join(" ")
}

#[test]
fn a_job_can_only_need_another_one() {
    let jobs = "jobs:\n  build: {}\n  Lint: {}\n  test:\n    needs: ";
    for (needs, expected) in [
        ("build", ""),
        ("[build, lint]", ""),
        (
            "biuld",
            "5 jobs.test.needs is no job of this workflow. Did you mean build?\n",
        ),
        (
            "[build, x]",
            "5 jobs.test.needs[1] is no job of this workflow. jobs has build, Lint, test.\n",
        ),
        (
            "\n      - bulid\n",
            "6 jobs.test.needs[0] is no job of this workflow. Did you mean build?\n",
        ),
        // the schema says that this is no job
        ("{x: 1}", ""),
        ("${{ x }}", ""),
    ] {
        assert_eq!(found(&format!("{jobs}{needs}"), Program::Workflow), expected, "{needs}");
    }
    assert_eq!(found("jobs: {a: {needs: b}}\nx: {{ y }} z\n", Program::Workflow), "");
    assert_eq!(offered(&format!("{jobs}HERE"), Program::Workflow), "build Lint");
    assert_eq!(
        offered(&format!("{jobs}[build, HERE]"), Program::Workflow),
        "build Lint"
    );
    assert_eq!(offered(&format!("{jobs}{{HERE: 1}}"), Program::Workflow), "");
}

const SHOP: &str = "\
services:
  web:
    USE
  db: {}
networks:
  back:
volumes: {data: }
secrets: {key: {file: x}}
";

#[test]
fn a_service_can_only_use_what_the_file_has() {
    let what = |what: &str| format!("3 services.web.{what}\n");
    for (used, expected) in [
        ("depends_on: [db]", String::new()),
        (
            "depends_on: [dbb]",
            what("depends_on[0] is no service of this file. Did you mean db?"),
        ),
        (
            "depends_on: {bd: {condition: x}}",
            what("depends_on.bd is no service of this file. services has web, db."),
        ),
        // Compose only warns about it
        ("depends_on: {x: {condition: x, required: false}}", String::new()),
        ("networks: [back, default]", String::new()),
        (
            "networks: {bakc: }",
            what("networks.bakc is no network of this file. Did you mean back?"),
        ),
        (
            "volumes: ['data:/x', './a:/a', '/a:/a', '~/a:/a', 'C:\\a:/a', '$PWD/a:/a', '${A}:/a', /anonymous]",
            String::new(),
        ),
        (
            "volumes: ['dta:/x']",
            what("volumes[0] is no volume of this file. Did you mean data?"),
        ),
        (
            "volumes: [{type: volume, source: dta}]",
            what("volumes[0].source is no volume of this file. Did you mean data?"),
        ),
        ("volumes: [{type: bind, source: dta}]", String::new()),
        ("secrets: [key, {source: key}]", String::new()),
        (
            "secrets: [{source: kye1}]",
            what("secrets[0].source is no secret of this file. secrets has key."),
        ),
        (
            "configs: [web]",
            what("configs[0] is no config of this file. Add it to configs."),
        ),
    ] {
        assert_eq!(found(&SHOP.replace("USE", used), Program::Compose), expected, "{used}");
    }
    for (used, expected) in [
        ("depends_on: [HERE]", "db"),
        ("depends_on: {HERE: }", "db"),
        ("networks: [HERE]", "back default"),
        ("volumes: [HERE]", "data"),
        ("volumes: [{type: volume, source: HERE}]", "data"),
        ("secrets: [HERE]", "key"),
        ("command: [HERE, x]", ""),
    ] {
        assert_eq!(
            offered(&SHOP.replace("USE", used), Program::Compose),
            expected,
            "{used}"
        );
    }
    // a volume can have the name of its service
    let same = SHOP.replace("USE", "volumes: [HERE]").replace("{data: }", "{web: }");
    assert_eq!(offered(&same, Program::Compose), "web");
}

#[test]
fn a_file_that_is_not_all_of_a_project_has_no_unknown_names() {
    let wrong = SHOP.replace("USE", "depends_on: [cache]");
    assert_eq!(found(&wrong, Program::Compose).lines().count(), 1);
    for more in ["include: [other.yml]\n", "---\nservices: {cache: {}}\n"] {
        assert_eq!(found(&format!("{wrong}{more}"), Program::Compose), "", "{more}");
    }
    assert_eq!(
        found(
            &wrong.replace("db: {}", "db: {extends: {service: x}}"),
            Program::Compose
        ),
        ""
    );
    // alone, a name says nothing about the file; next to others it is probably wrong
    let part = "services:\n  web:\n    depends_on: [cache]\n    networks: [back]\n    volumes: ['dta:/x']\nvolumes:\n  data:\n";
    let tree = parse(part);
    let count = |whole| unknown_names(&tree, Program::Compose, whole).len();
    assert_eq!((count(true), count(false)), (3, 1));
}

#[test]
fn what_a_merge_key_brings_counts_too() {
    let text = "x-a: &a\n  depends_on: [db, cache]\nservices:\n  web: {<<: *a}\n  api: {<<: *a}\n  db: {}\n";
    let expected = "2 x-a.depends_on[1] is no service of this file. services has web, api, db.\n";
    assert_eq!(found(text, Program::Compose), expected);
}

const KINDS: &str = r#"{"kinds": {"v1 Pod": "any", "v1 Service": "any", "apps/v1 Deployment": "any", "apps/v1 StatefulSet": "any"},
    "definitions": {"any": {"type": "object"}}}"#;
const POD: &str = "    metadata:
      labels: {app: web, tier: front}
    spec:
      containers:
        - volumeMounts:
            - name: data
      volumes:
        - name: data
";

fn deployment(selector: &str, pod: &str) -> String {
    format!(
        "apiVersion: apps/v1\nkind: Deployment\nspec:\n  selector:\n    matchLabels: {selector}\n  template:\n{pod}"
    )
}

fn in_object(text: &str) -> String {
    let (kinds, tree) = (parse(KINDS), parse(text));
    assert!(tree.problems().is_empty(), "{text}");
    shown(&Kinds::new(&[&kinds]).unwrap().check(&tree, 0, Role::Whole).findings)
}

#[test]
fn a_container_can_only_mount_what_the_pod_has() {
    let app = "{app: web}";
    let mount = "spec.template.spec.containers[0].volumeMounts[0].name is no volume of this pod.";
    let wrong = POD.replace("- name: data\n      vol", "- name: dta\n      vol");
    assert_eq!(in_object(&deployment(app, POD)), "");
    assert_eq!(
        in_object(&deployment(app, &wrong)),
        format!("12 {mount} Did you mean data?\n")
    );
    let none = POD.replace("      volumes:\n        - name: data\n", "");
    assert_eq!(
        in_object(&deployment(app, &none)),
        format!("12 {mount} Add it to volumes.\n")
    );
    // a claim is a volume of each pod
    let set = deployment(app, &none).replace("Deployment", "StatefulSet");
    assert_eq!(
        in_object(&format!(
            "{set}  volumeClaimTemplates:\n    - metadata: {{name: data}}\n"
        )),
        ""
    );
    // a patch, a name that something else writes, and a template
    for text in [
        format!("{none}        - $patch: replace\n").replace("- $patch", "  $patch"),
        wrong.replace("name: dta", "name: ${NAME}"),
        POD.replace("        - name: data\n", "        - name: ${NAME}\n"),
        wrong.replace("web,", "\"{{ .x }}\",") + "      {{- if .y }}\n      a: 1\n      {{- end }}\n",
    ] {
        let text = deployment(app, &text);
        let (kinds, tree) = (parse(KINDS), parse(&text));
        let findings = Kinds::new(&[&kinds]).unwrap().check(&tree, 0, Role::Whole).findings;
        assert_eq!(shown(&findings), "", "{text}");
    }
}

#[test]
fn a_selector_needs_the_labels_of_its_template() {
    assert_eq!(in_object(&deployment("{app: web, tier: front}", POD)), "");
    for (selector, expected) in [
        (
            "{app: wbe}",
            "app is no label of the template. It has another value there.",
        ),
        ("{aap: web}", "aap is no label of the template. Did you mean app?"),
        (
            "{version: x}",
            "version is no label of the template. Both need the same labels.",
        ),
    ] {
        let expected = format!("5 spec.selector.matchLabels.{expected}\n");
        assert_eq!(in_object(&deployment(selector, POD)), expected);
    }
    // Kustomize can add them
    let without = POD.replace("labels: {app: web, tier: front}", "name: x");
    assert_eq!(in_object(&deployment("{app: web}", &without)), "");
}

#[test]
fn volumes_and_labels_of_the_file_are_offered() {
    let kinds = parse(KINDS);
    let kinds = Kinds::new(&[&kinds]).unwrap();
    let offered = |text: &str| {
        let tree = parse(text);
        kinds.names_at(&tree, here(&tree)).join(" ")
    };
    let mount = POD.replace("- name: data\n      vol", "- name: HERE\n      vol");
    assert_eq!(offered(&deployment("{app: web}", &mount)), "data");
    assert_eq!(offered(&deployment("{HERE: }", POD)), "app tier");
    assert_eq!(offered(&deployment("{tier: HERE}", POD)), "front");
    let service = |selector: &str| {
        let before = deployment("{app: web}", POD);
        format!("{before}---\napiVersion: v1\nkind: Service\nspec:\n  selector: {selector}\n  x: 1\n")
    };
    assert_eq!(offered(&service("{HERE: }")), "app tier");
    assert_eq!(offered(&service("{app: HERE}")), "web");
    assert_eq!(offered(&service("{app: web}").replace("x: 1", "x: {app: HERE}")), "");
}

#[test]
fn many_names_take_no_longer() {
    let jobs: String = (0..4_000)
        .map(|job| format!("  j{job}:\n    needs: [j{}, k{job}]\n", job + 1))
        .collect();
    let text = format!("jobs:\n{jobs}");
    let tree = parse(&text);
    let start = Instant::now();
    assert_eq!(unknown_names(&tree, Program::Workflow, true).len(), 4_001);
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}
