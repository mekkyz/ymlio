//! `ymlio validate`.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const SCHEMA: &str = r##"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "image": {"type": "string"},
    "ports": {"$ref": "parts/ports.json#/definitions/ports"}
  }
}
"##;

const PORTS: &str = r#"{"definitions": {"ports": {"type": "array", "items": {"type": "integer"}}}}"#;

fn place() -> Workplace {
    Workplace::new(&[
        ("schema.json", SCHEMA),
        ("parts/ports.json", PORTS),
        ("a.yml", "image: x\nports: [80]\n"),
        ("conf/b.yml", "---\nimage: x\n---\nimages: hunter2\nports: [hunter2]\n"),
        ("conf/c.yaml", "{{- if .x }}\nimage: {{ .Values.image }}\n{{- end }}\n"),
    ])
}

#[test]
fn files_are_compared_with_a_schema() {
    let place = place();
    place.run(&["validate", "a.yml", "--schema", "schema.json"]).expect(
        0,
        "",
        &["no findings in 1 file, compared with schema.json"],
    );
    let line = "conf/b.yml:4:1: images is no key of this document. Did you mean image? (unknown-key)\n";
    let other = "conf/b.yml:5:9: ports[0] is a text, but it has to be a whole number. Look for a wrong indentation or a \
                 typing mistake. (wrong-type)\n";
    let all = place.run(&["validate", ".", "--schema", "schema.json"]);
    all.expect(
        1,
        &format!("{line}{other}"),
        &[
            "conf/c.yaml: template, only the keys and values that stand there are compared",
            "2 findings in 1 of 3 files, compared with schema.json",
        ],
    );
    let ran = place.run(&[
        "validate",
        "conf",
        "--schema",
        "schema.json",
        "--ignore",
        "unknown-key",
        "--exclude",
        "c.yaml",
    ]);
    ran.expect(1, other, &["1 finding in 1 file"]);
    let ran = place.run(&["validate", "conf", "--schema", "schema.json", "--ignore", "unknown-kye"]);
    ran.expect(2, "", &["there is no rule \"unknown-kye\"", "did you mean unknown-key"]);
    let sarif = place
        .run(&["validate", ".", "--schema", "schema.json", "--format", "sarif"])
        .output;
    assert!(
        sarif.contains("\"ruleId\": \"unknown-key\"")
            && sarif.contains("\"automationDetails\": {\"id\": \"validate/\"}")
            && !sarif.contains("hunter2"),
        "{sarif}"
    );
}

/// GitLab takes a finding with another fingerprint for a new one.
#[test]
fn gitlab_shows_a_finding_as_old_if_only_lines_above_it_change() {
    let place = place();
    let words = [
        "validate",
        "conf/b.yml",
        "--schema",
        "schema.json",
        "--format",
        "gitlab",
    ];
    let report = |line: usize| {
        format!(
            r#"[
  {{
    "description": "images is no key of this document. Did you mean image? (unknown-key)",
    "check_name": "unknown-key",
    "fingerprint": "4347d2d69a188def",
    "severity": "major",
    "location": {{"path": "conf/b.yml", "lines": {{"begin": {line}}}}}
  }},
  {{
    "description": "ports[0] is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)",
    "check_name": "wrong-type",
    "fingerprint": "95981ec2c0f42af8",
    "severity": "major",
    "location": {{"path": "conf/b.yml", "lines": {{"begin": {}}}}}
  }}
]
"#,
            line + 1
        )
    };
    place.run(&words).expect(1, &report(4), &["2 findings in 1 file"]);
    let text = place.read("conf/b.yml");
    place.write("conf/b.yml", &text.replace("---\nimages", "---\n# more\n\nimages"));
    place.run(&words).expect(1, &report(6), &[]);
    let ran = place.run(&["validate", "a.yml", "--schema", "schema.json", "--format", "gitlab"]);
    ran.expect(0, "[]\n", &[]);
}

#[test]
fn a_schema_finds_the_files_next_to_it() {
    let own = |id: &str| SCHEMA.replacen('{', &format!("{{\n  \"$id\": \"{id}\","), 1);
    let place = place();
    let input = "ports: [a]\n";
    for (name, schema) in [
        ("dir/schema.json", SCHEMA.to_string()),
        ("dir/own.json", own("https://example.com/v1/own.json")),
    ] {
        place.write(name, &schema);
        place.write("dir/parts/ports.json", PORTS);
        let words = ["validate", "-", "--schema", name];
        place.run_with(input, &words).expect(1, "standard input:1:9: ports[0] is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)\n", &[]);
        std::fs::remove_file(place.path("dir/parts/ports.json")).unwrap();
        let ran = place.run_with(input, &words);
        ran.expect(
            0,
            "",
            &["parts/ports.json is not there, so what the schema says in it is not checked"],
        );
        assert_eq!(ran.messages.matches("is not there").count(), 1, "{}", ran.messages);
    }
}

#[test]
fn a_missing_or_wrong_schema_is_explained() {
    let place = place();
    place.write("broken.json", "{\"type\": \n");
    for (words, expected) in [
        (vec!["a.yml"], "no file has a schema, so nothing was compared"),
        (vec!["--schema", "schema.json"], "FILE is missing"),
        (
            vec!["a.yml", "--schema", "nothing.json"],
            "there is no file nothing.json",
        ),
        (
            vec!["a.yml", "--schema", "https://example.com/a.json"],
            "ymlio never goes online",
        ),
        (vec!["-", "--schema", "-"], "cannot both be standard input"),
        (vec!["a.yml", "--schema", "broken.json"], "broken.json"),
    ] {
        place.run(&[&["validate"], &*words].concat()).expect(2, "", &[expected]);
    }
}

const DEPLOYMENT: &str = "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web}\nspec:\n  replcias: 2\n  selector: {}\n  \
                          template: {}\n";

#[test]
fn objects_of_kubernetes_need_no_schema_file() {
    let place = Workplace::new(&[
        ("k8s/web.yml", DEPLOYMENT),
        (
            "k8s/shop.yml",
            "apiVersion: example.com/v1\nkind: Shop\n---\napiVersion: apps/v1\nkind: Deploymnt\n",
        ),
        (
            "k8s/claim.yml",
            "apiVersion: resource.k8s.io/v1beta1\nkind: ResourceClam\n",
        ),
        ("k8s/values.yaml", "services: {web: {imagee: x}}\n"),
        (
            "k8s/open.yml",
            "apiVersion: {{ .Values.version }}\nkind: Ingress\nspecs: {}\n",
        ),
    ]);
    let line = "k8s/shop.yml:5:7: There is no such kind in apps/v1. Did you mean Deployment? (wrong-value)
k8s/web.yml:5:3: replcias is no key of spec in a Deployment. Did you mean replicas? (unknown-key)\n";
    let messages = [
        "there is no resource.k8s.io/v1beta1 ResourceClam, did you mean resource.k8s.io/v1beta1 ResourceClaim?",
        "2 objects without a schema, not compared: example.com/v1 Shop, resource.k8s.io/v1beta1 ResourceClam",
        "1 object whose kind a template writes, not compared",
        // a key called services makes no Compose file
        "1 file without a schema, not compared: k8s/values.yaml",
        "2 findings in 2 files, compared with Kubernetes 1.31 to 1.38",
    ];
    place.run(&["validate", "k8s"]).expect(1, line, &messages);
    let right = DEPLOYMENT.replace("replcias", "replicas");
    let ran = place.run_with(&right, &["validate", "-"]);
    ran.expect(0, "", &["no findings in 1 file, compared with Kubernetes 1.31 to 1.38"]);
    let ran = place.run(&["validate", "k8s/claim.yml"]);
    ran.expect(0, "", &["nothing was compared, because no object has a schema"]);
    let ran = place.run(&["validate", "k8s/values.yaml"]);
    ran.expect(
        2,
        "",
        &[
            "no file has a schema, so nothing was compared",
            "--schema FILE names one",
        ],
    );
}

#[test]
fn a_folder_can_have_signs_that_end_an_address() {
    // Windows allows no question mark in a name
    let more: &[&str] = if cfg!(windows) { &[] } else { &["what?"] };
    for folder in ["C#", "100%", "a%20b", "a%23b"].iter().chain(more) {
        let place = Workplace::new(&[]);
        place.write(&format!("{folder}/schema.json"), SCHEMA);
        place.write(&format!("{folder}/parts/ports.json"), PORTS);
        place.write(&format!("{folder}/a.yml"), "ports: [x]\n");
        let (file, schema) = (format!("{folder}/a.yml"), format!("{folder}/schema.json"));
        let ran = place.run(&["validate", &file, "--schema", &schema]);
        let message = "ports[0] is a text, but it has to be a whole number.";
        assert!(
            ran.code == 1 && ran.output.contains(message),
            "{folder}: {}{}",
            ran.output,
            ran.messages
        );
    }
}

#[test]
fn nothing_is_missing_in_a_patch_for_kustomize() {
    let patch = "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web}\nspec: {replicas: 3, template: {metadata: \
                 {labels: {app: web}}}}\n";
    let place = Workplace::new(&[
        ("base/other.yml", patch),
        ("prod/more/replicas.yml", patch),
        ("prod/wrong.yml", &patch.replace("replicas", "replcias")),
        ("prod/other.yml", &patch.replace("replicas", "forAnotherProgram")),
        (
            "prod/kustomization.yaml",
            "patches:\n  - path: ./more/replicas.yml\n  - wrong.yml\n  - other.yml\n",
        ),
        ("beside/manager/web.yml", patch),
        ("beside/manager/kustomization.yaml", "resources: [web.yml]\n"),
        (
            "beside/default/kustomization.yaml",
            "commonLabels: {app: web}\nbases: [../manager]\n",
        ),
        ("labels/web.yml", &patch.replace("replicas", "anything")),
        (
            "labels/kustomization.yaml",
            "commonLabels: {app: web}\nresources:\n  - web.yml\n",
        ),
    ]);
    let missing = "base/other.yml:4:1: spec needs the key selector. Add it. (missing-key)\n";
    let wrong =
        "prod/wrong.yml:4:8: replcias is no key of spec in a Deployment. Did you mean replicas? (unknown-key)\n";
    let ran = place.run(&["validate", "."]);
    let unknown = "labels/web.yml:4:8: anything is no key of spec in a Deployment. Look for a typing mistake or a wrong \
                   indentation. (unknown-key)\n";
    // only an old Kustomize took a name there
    let old = |line: usize| {
        let patch = line - 2;
        format!(
            "prod/kustomization.yaml:{line}:5: patches[{patch}] is a text, but it has to be a map. Look for a wrong indentation or a \
             typing mistake. (wrong-type)\n"
        )
    };
    ran.expect(
        1,
        &format!("{missing}{unknown}{}{}{wrong}", old(3), old(4)),
        &["5 findings in 4 of 10 files"],
    );
    place
        .run(&["validate", "prod/more/replicas.yml"])
        .expect(0, "", &["no findings in 1 file"]);
    place.write(
        "part.yml",
        "apiVersion: apps/v1\nkind: Deployment\nspec: {replicas: 3}\n",
    );
    let note = "1 object that something else seems to complete, so nothing is called missing: apps/v1 Deployment";
    place.run(&["validate", "part.yml"]).expect(0, "", &[note]);
}

#[test]
fn what_a_test_or_ytt_leaves_open_is_no_mistake() {
    let pod = "apiVersion: v1\nkind: Pod\nmetadata: {name: a}\n";
    let expression = format!("{pod}spec:\n  (length(containers)): 1\n  ~.(containers): {{name: a}}\n");
    let place = Workplace::new(&[
        ("kuttl/01-assert.yaml", &format!("{pod}spec: {{}}\n")),
        ("kuttl/02-errors.yaml", &format!("{pod}spec: {{}}\n")),
        ("chainsaw/chainsaw-test.yaml", "a: b\n"),
        ("chainsaw/expected.yaml", &expression),
        (
            "ytt.yml",
            "#@ load(\"@ytt:data\", \"data\")
apiVersion: v1
kind: Service
metadata: {name: a}
spec:
  ports:
    - port: #@ data.values.port
    #@ if data.values.metrics:
    - name: metrics
    #@ end
",
        ),
    ]);
    place
        .run(&["validate", "."])
        .expect(0, "", &["no findings in 4 files, compared with Kubernetes"]);
    place.write("kuttl/01-pod.yaml", &format!("{pod}spec: {{}}\n"));
    // the other documents of the file are complete
    place.write(
        "ytt.yml",
        "apiVersion: v1\nkind: Service\nmetadata: {name: a}\nspec: {ports: [{name: a}]}\n---\n#@ b\n",
    );
    let missing = "kuttl/01-pod.yaml:4:1: spec needs the key containers. Add it. (missing-key)
ytt.yml:4:16: spec.ports[0] needs the key port. Add it. (missing-key)
";
    place.run(&["validate", "."]).expect(1, missing, &[]);
}

#[test]
fn an_object_needs_a_name() {
    let text = "apiVersion: v1
kind: ConfigMap
data: {a: b}
---
apiVersion: v1
kind: List
items:
  - apiVersion: v1
    kind: Secret
    metadata: {labels: {a: b}}
  - apiVersion: v1
    kind: Pod
    metadata: {name: ''}
    spec: {containers: [{name: a}]}
---
apiVersion: v1
kind: Service
metadata:
name: web
";
    let place = Workplace::new(&[("a.yml", text)]);
    let expected = "a.yml:1:1: This ConfigMap needs the key metadata. Add it. (missing-key)
a.yml:10:5: items[0].metadata needs the key name. Add it. (missing-key)
a.yml:13:5: items[1].metadata needs the key name. Add it. (missing-key)
a.yml:18:1: metadata needs the key name. Add it. (missing-key)
a.yml:19:1: name is no key of a Service. The keys there are apiVersion, kind, metadata, spec, status. (unknown-key)
";
    place.run(&["validate", "a.yml"]).expect(1, expected, &[]);
    // the wrong key is enough
    place.write("a.yml", "apiVersion: v1\nkind: Secret\nmetadata: {nmae: a}\n");
    let expected = "a.yml:3:12: nmae is no key of metadata in a Secret. Did you mean name? (unknown-key)\n";
    place.run(&["validate", "a.yml"]).expect(1, expected, &[]);
}

#[test]
fn a_name_that_comes_from_somewhere_else_is_not_missing() {
    let secret = "apiVersion: v1\nkind: Secret\n";
    let with = |metadata: &str| format!("{secret}metadata: {metadata}\n");
    let pod = "apiVersion: v1\nkind: Pod\nmetadata: {labels: {a: b}}\nspec: {containers: [{name: a}]}\n";
    let place = Workplace::new(&[
        ("generated.yml", &with("{generateName: a-}")),
        ("merged.yml", &format!("{secret}metadata:\n  <<: {{name: a}}\n")),
        ("variable.yml", &with("${META}")),
        ("template.yml", &format!("{{{{ $x }}}}\n{}", with("{labels: {}}"))),
        (
            "list.yml",
            "apiVersion: v1\nkind: SecretList\nmetadata: {}\nitems: []\n",
        ),
        (
            "question.yml",
            "apiVersion: authorization.k8s.io/v1\nkind: SelfSubjectAccessReview\nspec: {}\n",
        ),
        // Jenkins and others start such a pod
        ("pod.yml", &format!("---\n{pod}---\n")),
        // only what the test looks at
        ("kuttl/01-assert.yaml", &with("{labels: {}}")),
        ("kuttl/02-errors.yaml", &with("{labels: {}}")),
        ("chainsaw/chainsaw-test.yaml", "a: b\n"),
        (
            "chainsaw/expected.yaml",
            &format!("{}(length(data)): 2\n", with("{labels: {}}")),
        ),
        ("part.yml", &with("{labels: {}}")),
        (
            "kustomization.yaml",
            "patches: [{path: part.yml, target: {kind: Secret}}]\n",
        ),
        // ytt
        (
            "ytt.yml",
            "#@ load(\"@ytt:data\", \"data\")
apiVersion: v1
kind: Service
metadata:
  name: #@ data.values.name
spec:
  ports:
    - port: #@ data.values.port
---
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata: #@ meta()
#@overlay/match by=\"kind\"
---
apiVersion: rbac.authorization.k8s.io/v1
kind: RoleBinding
",
        ),
    ]);
    place.run(&["validate", "."]).expect(
        0,
        "",
        &["no findings in 13 files, compared with Kubernetes 1.31 to 1.38 and Kustomize 5.8"],
    );
    // two objects are for the cluster
    place.write("pod.yml", &format!("{pod}---\n{secret}metadata: {{name: a}}\n"));
    let expected = "pod.yml:3:1: metadata needs the key name. Add it. (missing-key)\n";
    place.run(&["validate", "pod.yml"]).expect(1, expected, &[]);
}

/// Every line runs in a real project.
const WORKFLOW: &str = "description: x
cache-mode: read
on:
  push:
    branches: main
    paths:
  create:
    tags: [v*]
  merge_group:
    paths-ignore: ['**.md']
  repository_dispatch:
    types: rebuild
env:
  EMPTY:
jobs:
  test:
    runs-on: x
    strategy:
      matrix:
        features: ['', null, serde]
        include:
          - suffix:
    steps:
      - {uses: a/b@v1, with: {globs: }}
      - {run: x, background: true, id: one}
      - wait: one
";

#[test]
fn what_github_runs_is_no_finding() {
    let action =
        "name: x\nauthor: y\ninputs:\n  a: {type: string, required: true}\nruns: {using: composite, steps: []}\n";
    let place = Workplace::new(&[
        (".github/workflows/a.yml", WORKFLOW),
        ("action.yml", action),
        // of Ansible
        ("tasks/action.yml", "- name: x\n  debug:\n"),
    ]);
    place.run(&["validate", "."]).expect(
        0,
        "",
        &["no findings in 2 files, compared with the schema for GitHub workflows and the schema for GitHub actions"],
    );
    let wrong = "on:\n  pull_request:\n    push: {branch: x}\njobs:\n  a: {runs-on: x, brand-new: 1, step: []}\n";
    place.write(".github/workflows/a.yml", wrong);
    place.write("action.yml", &action.replace("required", "requried"));
    place.run(&["validate", "."]).expect(
        1,
        ".github/workflows/a.yml:3:5: push is no key of on.pull_request. It is a key of on, so look at the indentation. \
         (unknown-key)
.github/workflows/a.yml:5:33: step is no key of jobs.a. Did you mean steps? (unknown-key)
action.yml:4:21: requried is no key of inputs.a. Did you mean required? (unknown-key)
",
        &["brand-new is a key that this version of ymlio does not know, so it is not checked"],
    );
}

const PIPELINE: &str = "\
spec:
  inputs:
    count: {type: number, default: 2}
---
stages: [test]
variables:
  DEEP: {value: a, options: [a, b]}
.rules: &rules
  - {if: $CI_COMMIT_TAG, when: never}
.data: {scripts: [a], images: 1}
.base:
  cache:
  script: [a, [b, [c]]]
test:
  extends: .base
  stage: test
  needs:
  image: $[[ inputs.image ]]
  parallel: $[[ inputs.count ]]
  rules: [*rules, {when: manual}]
  environment: {action: verify}
  script: !reference [.base, script]
  retry: {max: 1, when: a_new_reason}
  artifacts: {paths: [], reports: {}}
";

const DEPENDABOT: &str = "\
version: 2
updates:
  - package-ecosystem: a-new-one
    directory: /
    schedule: {interval: weekly}
    reviewers: [a]
";

#[test]
fn what_gitlab_helm_and_dependabot_take_is_no_finding() {
    let chart =
        "name: 1\nversion: 1.0.0\nengine: gotpl\nkeywords:\nannotations: {a: true}\nmaintainers: [{email: a}]\n";
    let place = Workplace::new(&[
        (".gitlab-ci.yml", PIPELINE),
        (".gitlab/ci/part.yml", "x: {variables: {A: 1}}\n"),
        ("web/Chart.yaml", chart),
        (".github/dependabot.yml", DEPENDABOT),
    ]);
    place.run(&["validate", "."]).expect(
        0,
        "",
        &["no findings in 4 files, compared with the schema for GitLab CI/CD, the schema for Chart.yaml, the schema for Dependabot"],
    );
}

#[test]
fn what_gitlab_helm_and_dependabot_refuse_is_a_finding() {
    let pipeline = "default: {iamge: a}\nworkflow:\n  rules: [{when: nver}]\n.base: {script: a, stgae: x}\ntest:\n  script:\n    - echo: a\n  \
                    retry: {when: scrpt_failure}\n  image: [a]\n  brand-new: 1\n";
    let chart = "apiVersion: v2\nname: a\nversion: 1.0\nsource: [a]\ntype: app\n";
    let dependabot = "version: 2\nupdates:\n  - {package-ecosystem: dokcer, directory: /, schedule: {interval: hourly}}\n  - {package-ecosystem: \
                      npm, schdule: {}}\n";
    let place = Workplace::new(&[
        (".gitlab-ci.yml", pipeline),
        ("web/Chart.yaml", chart),
        (".github/dependabot.yml", dependabot),
    ]);
    let expected = "\
.github/dependabot.yml:3:25: updates[0].package-ecosystem has a value that is not allowed. Did you mean docker? (wrong-value)
.github/dependabot.yml:3:68: updates[0].schedule.interval has a value that is not allowed. Allowed: daily, weekly, monthly, quarterly, semiannually, yearly, cron. (wrong-value)
.github/dependabot.yml:4:5: updates[1] needs the key directory. Add it. (missing-key)
.github/dependabot.yml:4:30: schdule is no key of updates[1]. Did you mean schedule? (unknown-key)
.gitlab-ci.yml:1:11: iamge is no key of default. Did you mean image? (unknown-key)
.gitlab-ci.yml:3:18: workflow.rules[0].when has a value that is not allowed. Did you mean never? (wrong-value)
.gitlab-ci.yml:4:20: stgae is no key of \".base\". Did you mean stage? (unknown-key)
.gitlab-ci.yml:7:7: test.script[0] is a map, but it has to be a text or a list. If the colon belongs to the text, write the whole text in quotes. (wrong-type)
.gitlab-ci.yml:8:17: test.retry.when has a value that is not allowed. Did you mean script_failure? (wrong-value)
.gitlab-ci.yml:9:10: test.image is a list, but it has to be a text or a map. Write keys with a colon, without the dashes. (wrong-type)
web/Chart.yaml:3:10: version is a number, but it has to be a text. Write it in quotes. (wrong-type)
web/Chart.yaml:4:1: source is no key of this file. Did you mean sources? (unknown-key)
web/Chart.yaml:5:7: type has a value that is not allowed. Did you mean application? (wrong-value)
";
    place
        .run(&["validate", ".gitlab-ci.yml", "web/Chart.yaml", ".github/dependabot.yml"])
        .expect(
            1,
            expected,
            &["brand-new is a key that this version of ymlio does not know, so it is not checked"],
        );
}

const KUSTOMIZATION: &str = "\
apiVersion: kustomize.config.k8s.io/v1beta1
kind: ''
nameprefix: a-
resources: [a.yaml]
components:
images: [{name: a, newTag: '1.10', digest: }]
patches: [{path: a.yaml, target: {kind: Deployment}}]
patchesJson6902: [{path: a.yaml, target: {kind: Deployment, name: a}}]
vars: [{name: A, objref: {kind: Service, name: a, apiVersion: v1}, fieldRef: {fieldpath: metadata.name}}]
helmCharts: [{name: a, valuesInline: {any: {thing: 1}}}]
brand-new: 1
---
another: document
";

#[test]
fn what_kustomize_takes_is_no_finding() {
    let flux = "apiVersion: kustomize.toolkit.fluxcd.io/v1\nkind: Kustomization\nspec: {}\n";
    let component = "apiVersion: kustomize.config.k8s.io/v1alpha1\nkind: Component\n";
    let place = Workplace::new(&[
        ("a/kustomization.yaml", KUSTOMIZATION),
        ("b/kustomization.yml", flux),
        ("c/kustomization.yml", component),
        ("Kustomization", "namespace: a\n"),
    ]);
    place.run(&["validate", ".", "Kustomization"]).expect(
        0,
        "",
        &[
            "note: the built-in schema: brand-new is a key that this version of ymlio does not know, so it is not checked",
            "note: 1 object without a schema, not compared: kustomize.toolkit.fluxcd.io/v1 Kustomization",
            "no findings in 3 files, compared with Kustomize 5.8",
        ],
    );
}

#[test]
fn what_kustomize_refuses_is_a_finding() {
    let wrong = "apiVersion: kustomize.config.k8s.io/v1beta1\nkind: Component\nnmaePrefix: a-\nresources: [a.yaml, ]\npatches: [a.yaml]\n\
                 images: [{name: a, newTag: 1.10}]\ncommonLabels: {a: true}\nsortOptions: {order: lifo}\n\
                 configMapGenerator: [{name: a, behavior: mrege}]\nreplicas: [{name: a, count: many}]\n";
    let place = Workplace::new(&[("kustomization.yaml", wrong)]);
    let expected = "\
kustomization.yaml:1:13: apiVersion has a value that is not allowed. The only allowed value is kustomize.config.k8s.io/v1alpha1. (wrong-value)
kustomization.yaml:3:1: nmaePrefix is no key of this file. Did you mean namePrefix? (unknown-key)
kustomization.yaml:5:11: patches[0] is a text, but it has to be a map. Look for a wrong indentation or a typing mistake. (wrong-type)
kustomization.yaml:6:28: images[0].newTag is a number, but it has to be a text. Write it in quotes. (wrong-type)
kustomization.yaml:7:19: commonLabels.a is true or false, but it has to be a text. Write it in quotes. (wrong-type)
kustomization.yaml:8:22: sortOptions.order has a value that is not allowed. Did you mean fifo? (wrong-value)
kustomization.yaml:9:42: configMapGenerator[0].behavior has a value that is not allowed. Did you mean merge? (wrong-value)
kustomization.yaml:10:29: replicas[0].count is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)
";
    place
        .run(&["validate", "."])
        .expect(1, expected, &["compared with Kustomize 5.8"]);
}

#[test]
fn compose_takes_equal_items() {
    let place = Workplace::new(&[(
        "compose.yml",
        "services:\n  web: {image: x, environment: [A=1, B=1, A=1]}\n",
    )]);
    place.run(&["validate", "."]).expect(0, "", &["no findings in 1 file"]);
}

#[test]
fn what_another_file_or_the_server_adds_is_not_missing() {
    let place = Workplace::new(&[
        (
            "crd.yml",
            "apiVersion: apiextensions.k8s.io/v1
kind: CustomResourceDefinition
metadata: {name: a}
spec: {group: a, scope: x, names: {kind: A, plural: as}, versions: [{name: v1}]}
status: {conditions: [{type: x}]}
---
apiVersion: v1
kind: ConfigMapList
items:
",
        ),
        // --set or another file brings the rest
        ("chart/values.yaml", "imagee: x\npolicy:\n"),
        (
            "chart/values.schema.json",
            r#"{"required": ["name", "policy"], "properties": {"image": {}, "policy": {"type": "string"}},
                "additionalProperties": false}"#,
        ),
    ]);
    let line = "chart/values.yaml:1:1: imagee is no key of this file. Did you mean image? (unknown-key)\n";
    place
        .run(&["validate", "."])
        .expect(1, line, &["1 finding in 1 of 2 files"]);
}

#[test]
fn an_address_of_a_file_is_a_path() {
    let place = Workplace::new(&[("schema.json", r#"{"properties": {"a": {"type": "string"}}}"#)]);
    let folder = std::fs::canonicalize(place.path("schema.json")).unwrap();
    let path = folder.to_string_lossy().replace('\\', "/");
    let address = format!("file:///{}", path.trim_start_matches("//?/").trim_start_matches('/'));
    place.write("a.yml", &format!("# yaml-language-server: $schema={address}\na: 1\n"));
    place.run(&["validate", "a.yml"]).says(1, &["1 finding in 1 file"]);
}

#[test]
fn null_takes_a_key_out_of_the_values_of_helm() {
    let place = Workplace::new(&[
        ("chart/values.yaml", "min: 1\nmax: null\n"),
        ("chart/values.schema.json", ""),
    ]);
    for schema in [
        r#"{"not": {"properties": {"max": {"type": "integer"}}, "required": ["min", "max"]}}"#,
        r#"{"oneOf": [{"required": ["min"]}, {"required": ["max"]}]}"#,
        r#"{"if": {"required": ["max"]}, "then": {"properties": {"min": {"type": "string"}}}}"#,
    ] {
        place.write("chart/values.schema.json", schema);
        place.run(&["validate", "chart"]).expect(0, "", &["no findings"]);
    }
}

#[test]
fn a_comment_allows_a_finding() {
    let place = Workplace::new(&[(
        "compose.yml",
        "services:\n  web:\n    imagee: x # ymlio: ignore unknown-key\n    # ymlio: ignore boolean-word, unknown-key\n    \
         portss: no\n    restrat: x\n",
    )]);
    let line = "compose.yml:6:5: restrat is no key of services.web. Did you mean restart? (unknown-key)\n";
    place.run(&["validate", "compose.yml"]).expect(1, line, &["1 finding"]);
    // both commands know the names of each other
    place.run(&["lint", "compose.yml"]).expect(0, "", &["no findings"]);
    place.write("compose.yml", "# ymlio: ignore file unknown-key\nservicess:\n");
    place.run(&["validate", "compose.yml"]).expect(0, "", &["no findings"]);
    place.write("compose.yml", "a: 1\n# ymlio: ignore unknwn-key\n");
    for command in ["validate", "lint"] {
        let messages = ["compose.yml: line 2: there is no rule \"unknwn-key\""];
        place.run(&[command, "compose.yml"]).expect(2, "", &messages);
    }
}

#[test]
fn comments_in_json_are_no_keys() {
    let schema = "// a map\n{\"additionalProperties\": false, /* all */ \"properties\": {\"a\": {}, \"b\": {}}}\n";
    let place = Workplace::new(&[
        ("schema.json", schema),
        (
            "a.json",
            "{\n  // one\n  \"a\": 1, // two\n  \"b\": 2,\n  \"c\": \"http://x\"\n}\n",
        ),
    ]);
    let line = "a.json:5:3: c is no key of this file. The keys there are a, b. (unknown-key)\n";
    place
        .run(&["validate", "a.json", "--schema", "schema.json"])
        .expect(1, line, &["1 finding"]);
}

#[test]
fn the_name_of_a_file_chooses_its_schema() {
    let place = Workplace::new(&[
        ("compose.yml", "services:\n  web: {imagee: x}\n"),
        (
            ".github/workflows/test.yml",
            "on: push\njobs:\n  a: {runs_on: x, steps: [{run: x}]}\n",
        ),
        (
            "action.yml",
            "name: x\ndescription: x\nruns: {using: composite, stepz: []}\n",
        ),
        ("k8s.yml", DEPLOYMENT),
    ]);
    let ran = place.run(&["validate", "."]);
    ran.says(
        1,
        &["compared with Kubernetes 1.31 to 1.38, the Compose Specification, the schema for GitHub workflows"],
    );
    for part in [
        "test.yml:3:7: runs_on is no key of jobs.a. Did you mean runs-on?",
        "action.yml:3:26: stepz is no key of runs. Did you mean steps?",
        "compose.yml:2:9: imagee is no key of services.web. Did you mean image?",
        "k8s.yml:5:3: replcias is no key",
    ] {
        assert!(ran.output.contains(part), "{part} is not in {}", ran.output);
    }
    let both = place.run(&["validate", "compose.yml", "k8s.yml"]);
    both.says(
        1,
        &["compared with Kubernetes 1.31 to 1.38 and the Compose Specification"],
    );
}

#[test]
fn a_definition_of_a_kind_can_be_the_schema() {
    let definition = "kind: CustomResourceDefinition
spec:
  group: example.com
  names: {kind: Shop}
  versions:
    - name: v1
      schema: {openAPIV3Schema: {type: object, properties: {spec: {type: object, properties: {size: {type: integer}}}}}}
";
    let place = Workplace::new(&[
        ("crds/shop.yml", definition),
        ("crds/other.yml", "a: {{ x }}\n{{- if }}\n"),
        (
            "k8s/shop.yml",
            "apiVersion: example.com/v1\nkind: Shop\nspec: {sizes: 1}\n",
        ),
        ("k8s/web.yml", DEPLOYMENT),
        ("empty/a.yml", "a: 1\n"),
    ]);
    let shop = "k8s/shop.yml:3:8: sizes is no key of spec in a Shop. Did you mean size? (unknown-key)\n";
    let web = "k8s/web.yml:5:3: replcias is no key of spec in a Deployment. Did you mean replicas? (unknown-key)\n";
    for schema in ["crds", "crds/shop.yml"] {
        let ran = place.run(&["validate", "k8s", "--schema", schema]);
        let last = format!("2 findings in 2 files, compared with Kubernetes 1.31 to 1.38 and {schema}");
        ran.expect(1, &format!("{shop}{web}"), &[&last]);
    }
    let ran = place.run(&["validate", "k8s", "--schema", "empty"]);
    ran.expect(2, "", &["there is no CustomResourceDefinition in empty"]);
}

#[test]
fn a_file_can_name_its_own_schema() {
    let with = |comment: &str, rest: &str| format!("# hello\n{comment}\n{rest}");
    let place = Workplace::new(&[
        ("schema.json", SCHEMA),
        ("parts/ports.json", PORTS),
        (
            "conf/a.yml",
            &with("# yaml-language-server: $schema=../schema.json", "imagee: x\n"),
        ),
        ("conf/b.yml", &with("# $schema: ../schema.json", "imagee: x\n")),
        (
            "conf/c.yml",
            &with(
                "# yaml-language-server: $schema=https://json.schemastore.org/github-action.json",
                "nam: x\n",
            ),
        ),
        (
            "conf/d.yml",
            &with(
                "# yaml-language-server: $schema=https://example.com/a.json?x=1&y=$(id)",
                "a: 1\n",
            ),
        ),
        (
            "conf/e.yml",
            &with("# yaml-language-server: $schema=nothing.json", "a: 1\n"),
        ),
        (
            "conf/f.yml",
            &with("# yaml-language-server: $schema=../secret.txt", "a: 1\n"),
        ),
        ("secret.txt", "password: [hunter2\n"),
        ("chart/values.yaml", "imagee: x\n"),
        ("chart/values.schema.json", SCHEMA),
        ("chart/values-prod.yaml", "imagee: x\n"),
    ]);
    let ran = place.run(&["validate", "."]);
    ran.says(1, &[
        "conf/d.yml names a schema on the internet, and ymlio never goes online: curl -fLO 'https://example.com/a.json?x=1&y=$(id)'",
        "conf/e.yml names the schema conf/nothing.json, which is not there",
        "names the schema conf/../secret.txt, which cannot be read",
        "4 files without a schema, not compared: chart/values-prod.yaml, conf/d.yml, conf/e.yml, conf/f.yml",
    ]);
    assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    for file in ["conf/a.yml:3:1", "conf/b.yml:3:1", "chart/values.yaml:1:1"] {
        let line = format!("{file}: imagee is no key of this file. Did you mean image?");
        assert!(ran.output.contains(&line), "{line} is not in {}", ran.output);
    }
    assert!(
        ran.output
            .contains("conf/c.yml:3:1: nam is no key of this file. Did you mean name?"),
        "{}",
        ran.output
    );
    // the word of the user counts more
    let ran = place.run(&["validate", "conf/c.yml", "--schema", "schema.json"]);
    ran.expect(
        1,
        "conf/c.yml:3:1: nam is no key of this file. The keys there are image, ports. (unknown-key)\n",
        &[],
    );
}
