//! `confq validate` and names that a file uses and does not have.
#![allow(clippy::unwrap_used, reason = "a wrong answer has to stop the test")]

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const NO_NETWORK: &str = "services:\n  web:\n    image: x\n    networks: [back]\n";
const OTHER_NETWORK: &str = "services:\n  web:\n    image: x\n    networks: [bakc]\nnetworks:\n  back:\n";
const DEPLOYMENT: &str = "\
apiVersion: apps/v1
kind: Deployment
metadata: {name: web}
spec:
  selector:
    matchLabels: {app: web}
  template:
    metadata:
      labels: {app: web}
    spec:
      containers:
        - name: web
          image: x
          volumeMounts:
            - {name: data, mountPath: /x}
";

#[test]
fn a_name_that_is_not_there_is_a_finding() {
    let place = Workplace::new(&[
        ("a/shop/compose.yml", OTHER_NETWORK),
        ("a/deployment.yml", DEPLOYMENT),
        (
            "b/.github/workflows/test.yml",
            "on: push\njobs:\n  build: {runs-on: x, steps: [{run: a}]}\n  test: {needs: biuld, runs-on: x, steps: [{run: a}]}\n",
        ),
    ]);
    place.run(&["validate", "a"]).expect(
        1,
        "a/deployment.yml:15:22: spec.template.spec.containers[0].volumeMounts[0].name is no volume of this pod. \
         Add it to volumes. (unknown-name)\n\
         a/shop/compose.yml:4:16: services.web.networks[0] is no network of this file. Did you mean back? (unknown-name)\n",
        &["2 findings in 2 files, compared with Kubernetes 1.31 to 1.38 and the Compose Specification"],
    );
    let ran = place.run(&["validate", "b/.github/workflows/test.yml", "--ignore", "wrong-type"]);
    let expected = "b/.github/workflows/test.yml:4:17: jobs.test.needs is no job of this workflow. Did you mean build? (unknown-name)\n";
    assert_eq!(ran.output, expected);
    let ran = place.run(&[
        "validate",
        "a",
        "b/.github/workflows/test.yml",
        "--ignore",
        "unknown-name",
    ]);
    assert_eq!((ran.code, ran.output.as_str()), (0, ""));
}

const PIPELINE: &str = "\
stages: [build, check]
.base: {stage: chekc, script: [a]}
build:
  extends: .bsae
  stage: buidl
  script: [a]
  parallel: 2
  environment: {name: x, on_stop: stop}
test:
  extends: [.base]
  stage: check
  needs: [biuld, build 1/2, {job: other, optional: true}, {job: far, pipeline: $ID}, [build, $JOB]]
  dependencies: !reference [.base, dependencies]
  script: !reference [.base, script]
late: {stage: deploy, needs: , script: [a]}
last: {stage: .post, script: [a]}
";

#[test]
fn a_pipeline_of_gitlab_names_its_stages_and_jobs() {
    let place = Workplace::new(&[(".gitlab-ci.yml", PIPELINE), ("part.gitlab-ci.yml", PIPELINE)]);
    let expected = "\
.gitlab-ci.yml:4:12: build.extends is no job of this file. Did you mean .base? (unknown-name)
.gitlab-ci.yml:5:10: build.stage is no stage of this file. Did you mean build? (unknown-name)
.gitlab-ci.yml:8:35: build.environment.on_stop is no job of this file. The file has build, test, late, last. (unknown-name)
.gitlab-ci.yml:12:11: test.needs[0] is no job of this file. Did you mean build? (unknown-name)
.gitlab-ci.yml:15:15: late.stage is no stage of this file. stages has build, check, .pre, .post. (unknown-name)
";
    let answer = ["5 findings in 1 file, compared with the schema for GitLab CI/CD"];
    place.run(&["validate", ".gitlab-ci.yml"]).expect(1, expected, &answer);
    // another file can have the rest
    place
        .run(&["validate", "part.gitlab-ci.yml"])
        .expect(0, "", &["no findings"]);
    place.write(".gitlab-ci.yml", &format!("include: part.gitlab-ci.yml\n{PIPELINE}"));
    place
        .run(&["validate", ".gitlab-ci.yml"])
        .expect(0, "", &["no findings"]);
    place.write(
        ".gitlab-ci.yml",
        "a: {stage: test, script: [a]}\nb: {stage: tset, script: [a]}\n",
    );
    let expected = ".gitlab-ci.yml:2:12: b.stage is no stage of this file. Did you mean test? (unknown-name)\n";
    place
        .run(&["validate", ".gitlab-ci.yml"])
        .expect(1, expected, &["1 finding"]);
}

/// The findings for a Compose file next to these other files.
fn findings(file: &str, text: &str, others: &[(&str, &str)]) -> usize {
    let files: Vec<_> = [(file, text)].iter().chain(others).copied().collect();
    let place = Workplace::new(&files);
    place.run(&["validate", file]).output.lines().count()
}

#[test]
fn a_compose_file_can_be_a_part() {
    let file = "all/shop/compose.yml";
    assert_eq!(findings(file, NO_NETWORK, &[]), 1);
    assert_eq!(
        findings(
            file,
            NO_NETWORK,
            &[("all/shop/composer.yml", ""), ("all/other/x.yml", "")]
        ),
        1
    );
    // another file in the same folder or above it can have the name
    for other in [
        "all/shop/compose.prod.yml",
        "all/shop/docker-compose-dev.yaml",
        "all/compose.yml",
        "all/compose.x.yml",
    ] {
        assert_eq!(findings(file, OTHER_NETWORK, &[(other, "")]), 0, "{other}");
    }
    assert_eq!(
        findings(
            file,
            OTHER_NETWORK,
            &[("all/shop/.env", "COMPOSE_FILE=compose.yml:../x.yml\n")]
        ),
        0
    );
    assert_eq!(findings("all/shop/compose.prod.yml", OTHER_NETWORK, &[]), 0);
    // one in the folder beside it is often another project, so the file has to have other names
    let beside = [("all/db/compose.yml", "")];
    assert_eq!(
        (
            findings(file, NO_NETWORK, &beside),
            findings(file, OTHER_NETWORK, &beside)
        ),
        (0, 1)
    );
}

#[test]
fn a_patch_of_kustomize_mounts_what_another_file_has() {
    let kustomization = ("kustomization.yml", "patches:\n  - path: web.yml\n");
    let place = Workplace::new(&[("web.yml", DEPLOYMENT), kustomization]);
    assert_eq!(place.run(&["validate", "web.yml"]).output, "");
}
