//! The jobs on the page about GitLab, with a folder as the server.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

#[cfg(test)]
mod workplace;

use std::process::Command;
use workplace::Workplace;

const COMPOSE: &str = "services:\n  web:\n    image: ghcr.io/shop/web:1.0 # tested\n    replicas: 1\n";

/// The lines of a job on the page. `apk` is only in the image.
fn job(name: &str) -> String {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/gitlab.md");
    let page = std::fs::read_to_string(page).unwrap();
    let start = format!("```yaml\n{name}:\n");
    let text = page.split(&start).nth(1).unwrap().split("```").next().unwrap();
    let place = Workplace::new(&[(".gitlab-ci.yml", &format!("{name}:\n{text}"))]);
    let list = |key: &str| {
        let path = format!("{name}.{key}[*]");
        place.run(&["get", ".gitlab-ci.yml", &path]).output
    };
    let script = list("script");
    assert!(!script.is_empty(), "{name}");
    (list("before_script") + &script)
        .lines()
        .filter(|line| !line.starts_with("apk "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs lines as a job does, and gives the exit code and the messages.
fn run(place: &Workplace, folder: &str, lines: &str, variables: &[(&str, &str)]) -> (i32, String) {
    let path = std::env::var("PATH").unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_ymlio")).parent().unwrap();
    let ran = Command::new("sh")
        .args(["-ec", &format!("exec 2>&1\n{lines}")])
        .current_dir(place.path(folder))
        .env_clear()
        .env("PATH", format!("{}:{path}", program.display()))
        .env("HOME", place.path(""))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("CI_REPOSITORY_URL", place.path("server"))
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    (ran.status.code().unwrap(), String::from_utf8(ran.stdout).unwrap())
}

/// A server with one commit on `main`, and the folder `job` with this commit and without a branch, as GitLab makes it.
fn server() -> Workplace {
    let place = Workplace::new(&[("work/compose.yml", COMPOSE)]);
    let lines = "git config --global user.name Ada && git config --global user.email ada@example.org
        git init -q -b main . && git add . && git commit -q -m start
        git clone -q --bare . ../server && git remote add origin ../server
        git clone -q ../server ../job && cd ../job && git checkout -q --detach";
    let (code, output) = run(&place, "work", lines, &[]);
    assert_eq!(code, 0, "{output}");
    place
}

fn on_server(place: &Workplace, branch: &str) -> String {
    run(place, "server", &format!("git show {branch}:compose.yml"), &[]).1
}

#[test]
fn the_report_of_a_merge_request_is_written_and_the_job_fails() {
    let place = server();
    place.write("job/compose.yml", &format!("{COMPOSE}    tty: no\n"));
    let (code, output) = run(&place, "job", &job("lint-yaml"), &[]);
    assert_eq!((code, output.as_str()), (1, "1 finding in 1 file\n"));
    let report = place.read("job/gl-code-quality-report.json");
    assert!(
        report.contains("\"location\": {\"path\": \"compose.yml\", \"lines\": {\"begin\": 5}}"),
        "{report}"
    );
}

#[test]
fn a_new_image_version_is_committed_once() {
    let place = server();
    let variables = [("TAG", "1.1"), ("CI_COMMIT_BRANCH", "main")];
    for _ in 0..2 {
        let (code, output) = run(&place, "job", &job("new-image"), &variables);
        assert_eq!(code, 0, "{output}");
        assert_eq!(on_server(&place, "main"), COMPOSE.replace("1.0", "1.1"));
    }
    let count = run(&place, "server", "git rev-list --count main", &[]);
    assert_eq!(count, (0, "2\n".into()));
}

#[test]
fn a_merge_takes_both_changes_or_pushes_nothing() {
    for (theirs, ours, merged) in [
        (("1.0", "1.1"), ("replicas: 1", "replicas: 3"), true),
        (("replicas: 1", "replicas: 2"), ("replicas: 1", "replicas: 3"), false),
    ] {
        let place = server();
        let change = |text: &str, (old, new): (&str, &str)| text.replace(old, new);
        place.write("work/compose.yml", &change(COMPOSE, theirs));
        run(
            &place,
            "work",
            "git commit -qam theirs && git push -q origin main && git switch -qc mine HEAD~1",
            &[],
        );
        let mine = change(COMPOSE, ours);
        place.write("work/compose.yml", &mine);
        run(&place, "work", "git commit -qam ours && git push -q origin mine", &[]);
        run(
            &place,
            "job",
            "git fetch -q origin mine && git checkout -q --detach FETCH_HEAD",
            &[],
        );
        let variables = [
            ("CI_MERGE_REQUEST_TARGET_BRANCH_NAME", "main"),
            ("CI_MERGE_REQUEST_SOURCE_BRANCH_NAME", "mine"),
        ];
        let (code, output) = run(&place, "job", &job("merge-yaml"), &variables);
        assert_eq!(code == 0, merged, "{output}");
        let wanted = if merged { change(&mine, theirs) } else { mine };
        assert_eq!(on_server(&place, "mine"), wanted, "{output}");
    }
}
