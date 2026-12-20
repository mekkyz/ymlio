//! Commands for several files: split, combine, check, diff, lint, and changes in many files.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

const SHOP: &str = "kind: Deployment\nmetadata: {name: shop}\nspec:\n  replicas: 1 # small\n  containers:\n    - {name: web, image: \"nginx:1.27\"}\n    \
                    - {name: log, image: fluent}\n";
const MAIL: &str = "kind: Deployment\nmetadata: {name: mail}\nspec:\n  replicas: 2\n---\nkind: Service\nmetadata: {name: mail}\nspec: {}\n";

fn kubernetes() -> Workplace {
    Workplace::new(&[
        ("k8s/shop.yml", SHOP),
        ("k8s/deep/mail.yaml", MAIL),
        ("k8s/service.yml", "kind: Service\nspec: {}\n"),
        ("k8s/README.md", "replicas: 1\n"),
        ("k8s/.git/x.yml", "kind: Deployment\nspec: {replicas: 7}\n"),
    ])
}

#[test]
fn many_files_are_changed_at_once() {
    let place = kubernetes();
    let before = place.all();
    let list = "k8s/deep/mail.yaml:4  spec.replicas  2 -> 3\nk8s/shop.yml:4        spec.replicas  1 -> 3\n";
    let change = |word: &'static str| vec!["set", word, "spec.replicas", "3", "--where", "kind=Deployment"];
    for word in ["k8s", "k8s/", "k8s//**/*.y*ml", "k8s/**/*.y*ml"] {
        place.run(&[change(word), vec!["--dry-run"]].concat()).expect(
            0,
            list,
            &["2 values in 2 files would change, 1 file has no document with kind=Deployment. Nothing was written."],
        );
    }
    assert_eq!(place.all(), before);
    place
        .run(&change("k8s"))
        .expect(0, "", &[list, "2 values in 2 files changed"]);
    assert_eq!(place.read("k8s/shop.yml"), SHOP.replace("replicas: 1", "replicas: 3"));
    assert_eq!(
        place.read("k8s/deep/mail.yaml"),
        MAIL.replace("replicas: 2", "replicas: 3")
    );
    assert_eq!(place.names(), before.into_keys().collect::<Vec<_>>());
    place
        .run(&change("k8s"))
        .expect(0, "", &["0 values in 0 files changed, 2 are so already"]);
}

/// A folder and a pattern can be written in several ways, and the files below it have to be found again for writing.
#[test]
fn many_files_are_written_however_the_folder_is_spelled() {
    let words = [
        "k8s/",
        "./k8s",
        "k8s//*.yml",
        "./k8s/./*.yml",
        "k8s/../k8s/*.yml",
        "*/*.yml",
        ".",
    ];
    let for_windows: &[&str] = if cfg!(windows) {
        &["k8s\\", ".\\k8s", "k8s\\*.yml"]
    } else {
        &[]
    };
    for word in words.iter().chain(for_windows) {
        let place = kubernetes();
        let result = place.run(&["set", word, "spec.replicas", "5", "--where", "metadata.name=shop"]);
        result.expect(0, "", &["1 value in 1 file changed"]);
        assert_eq!(
            place.read("k8s/shop.yml"),
            SHOP.replace("replicas: 1", "replicas: 5"),
            "{word}"
        );
    }
}

#[test]
fn items_are_found_by_their_name_in_many_files() {
    let place = kubernetes();
    let image = "spec.containers[name=web].image";
    place.run(&["set", "k8s/*.yml", image, "nginx:1.29"]).expect(
        0,
        "",
        &[
            "k8s/shop.yml:6  spec.containers[0].image  \"nginx:1.27\" -> \"nginx:1.29\"",
            "1 file has no such value",
        ],
    );
    assert_eq!(place.read("k8s/shop.yml"), SHOP.replace("1.27", "1.29"));
    place
        .run(&["set", "k8s/*.yml", "spec.containers[+]", "{name: new}"])
        .expect(0, "", &["spec.containers[2]  new: {name: new}"]);
    assert!(
        place
            .read("k8s/shop.yml")
            .ends_with("image: fluent}\n    - {name: new}\n")
    );
    place
        .run(&["delete", "k8s", "spec.containers[name=log]"])
        .expect(0, "", &["removed: {name: log, image: fluent}"]);
    assert!(!place.read("k8s/shop.yml").contains("log"));
}

#[test]
fn one_wrong_file_stops_all_changes() {
    let place = kubernetes();
    place.write("k8s/broken.yml", "a: b: c\n");
    place.write(
        "k8s/anchor.yml",
        "kind: Deployment\nspec: {replicas: &r 1, other: *r}\n",
    );
    let before = place.all();
    place
        .run(&["set", "k8s", "spec.replicas", "3", "--where", "kind=Deployment"])
        .expect(2, "", &["nothing was written, because of 1 file", "k8s/broken.yml:1: "]);
    place
        .run(&[
            "delete",
            "k8s/[a-d]*.yml",
            "spec.replicas",
            "--where",
            "kind=Deployment",
        ])
        .expect(
            2,
            "",
            &[
                "nothing was written, because of 2 files",
                "k8s/anchor.yml",
                "k8s/broken.yml",
            ],
        );
    assert_eq!(place.all(), before);
}

#[test]
fn a_change_of_many_files_is_never_a_guess() {
    let place = kubernetes();
    place.write(
        "k8s/chart.yaml",
        "{{ if .x }}\nkind: Deployment\nspec: {replicas: 1}\n{{ end }}\n",
    );
    place.write("other/none.yml", "kind: Deployment\nspec: {}\n");
    let before = place.all();
    for (arguments, messages) in [
        (
            vec!["set", "k8s", "kind", "Pod"],
            vec![
                "k8s/deep/mail.yaml: 2 documents have kind",
                "--where",
                "--all-documents",
            ],
        ),
        (
            vec!["set", "k8s", "nothing.here", "1"],
            vec!["none of the 4 files has nothing.here"],
        ),
        (
            vec!["set", "k8s", "spec.replicas", "1", "--where", "kind=Pod"],
            vec!["none of the 4 files has a document with kind=Pod"],
        ),
        (
            vec!["set", "k8s", "spec.replica", "1", "--where", "kind=Deployment"],
            vec![
                "no document with kind=Deployment has spec.replica",
                "did you mean ymlio set k8s spec.replicas 1 --where kind=Deployment",
            ],
        ),
        (
            vec!["set", "other", "spec.replicas", "1", "--where", "kind=Deployment"],
            vec!["ymlio set other spec.replicas 1 --where kind=Deployment --create adds it"],
        ),
        (
            vec!["set", "k8s/*.yml", "spec", "x"],
            vec![
                "k8s/shop.yml: spec is a map with 2 keys, and x would replace all of it",
                "nothing was written",
            ],
        ),
        (
            vec!["set", "k8s/*.yml:3", "x"],
            vec!["a line leads to a value of one file only"],
        ),
        (
            vec!["set", "k8s/*.x", "a", "1"],
            vec!["no file fits the pattern k8s/*.x"],
        ),
        (
            vec!["set", "k8s", "kind", "Pod", "--document", "1"],
            vec!["use --where for several"],
        ),
        (
            vec!["set", "k8s/service.yml", "k8s/shop.yml", "spec.replicas", "3"],
            vec![
                "k8s/shop.yml is a file and not a path",
                "put a pattern for several files in quotes",
            ],
        ),
    ] {
        place.run(&arguments).expect(2, "", &messages);
    }
    assert_eq!(place.all(), before);
    place
        .run(&["set", "k8s", "spec.replicas", "5", "--where", "kind=Deployment", "-n"])
        .expect(
            0,
            "k8s/deep/mail.yaml:4  spec.replicas  2 -> 5\nk8s/shop.yml:4        spec.replicas  1 -> 5\n",
            &["k8s/chart.yaml is a template and left out"],
        );
    place
        .run(&[
            "set",
            "other",
            "spec.replicas",
            "5",
            "--where",
            "kind=Deployment",
            "--create",
        ])
        .expect(0, "", &["other/none.yml:3  spec.replicas  new: 5"]);
    assert_eq!(place.read("other/none.yml"), "kind: Deployment\nspec:\n  replicas: 5\n");
}

#[test]
fn the_circle_of_split_change_and_combine() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let back = "the way back: ymlio combine services --into compose.yml --at services";
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
        .expect(0, "", &["created services/web.yml\ncreated services/db.yml", back]);
    place.run(&["split", "compose.yml:2", "-o", "services"]).expect(
        0,
        "",
        &["nothing to do, the parts are there already (2 files)", back],
    );
    let combine = ["combine", "services", "--into", "compose.yml", "--at", "services"];
    place
        .run(&combine)
        .expect(0, "", &["compose.yml stays as it is, nothing is different"]);
    assert_eq!(place.read("compose.yml"), COMPOSE);
    place.write(
        "services/web.yml",
        &place.read("services/web.yml").replace("1.25", "1.29"),
    );
    place.run(&["check", "compose.yml:2", "services"]).expect(
        1,
        "services/web.yml: ~ image: nginx:1.25 -> nginx:1.29\n",
        &["1 of 2 parts is missing or different"],
    );
    place.run(&[&combine[..], &["-n"]].concat()).expect(
        0,
        &place.run(&[&combine[..], &["-n"]].concat()).output,
        &[
            "replaced: services.web (line 4) with services/web.yml",
            "nothing was written",
        ],
    );
    place.run(&combine).expect(
        0,
        "",
        &["changed compose.yml (1 line changed, 9 stay exactly as they are)"],
    );
    assert_eq!(place.read("compose.yml"), COMPOSE.replace("1.25", "1.29"));
    std::fs::remove_file(place.path("services/db.yml")).unwrap();
    place.run(&combine).expect(
        2,
        "",
        &["the part db.yml is missing", "--delete --dry-run shows what would go"],
    );
    place.run(&[&combine[..], &["--delete"]].concat()).expect(
        0,
        "",
        &["removed: services.db (line 10), because services/db.yml is gone"],
    );
}

#[test]
fn check_says_how_to_go_on() {
    let compose = "services:\n  web: {a: 1}\n  db: {a: 1}\n";
    let place = Workplace::new(&[("compose.yml", compose)]);
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "parts"])
        .expect(0, "", &[]);
    place
        .run(&["check", "compose.yml", "parts"])
        .expect(1, "parts/services.yml: the file is missing\nparts/db.yml: the file has no entry in compose.yml\nparts/web.yml: the file has no entry in compose.yml\n", &["tip: use the same --at, --by and --name as for the split"]);
    place.write("parts/web.yml", "{a: 2}\n");
    let said = [
        "tip: ymlio combine parts --into compose.yml --at services puts the parts into compose.yml",
        "tip: ymlio split compose.yml -o parts --force --at services writes the parts anew",
    ];
    place
        .run(&["check", "compose.yml", "parts", "--at", "services"])
        .expect(1, "parts/web.yml: ~ a: 1 -> 2\n", &said);
    place
        .run(&["split", "compose.yml", "-o", "parts", "--force", "--at", "services"])
        .expect(0, "", &[]);
    place
        .run(&["check", "compose.yml", "parts", "--at", "services"])
        .expect(0, "", &["compose.yml fits, 2 parts checked"]);
}

/// Only Linux has two files whose names differ in capital letters.
#[cfg(target_os = "linux")]
#[test]
fn a_part_with_another_capital_letter_is_never_ignored() {
    let place = Workplace::new(&[("c.yml", "s:\n  web:\n    image: a\n")]);
    place
        .run(&["split", "c.yml", "--at", "s", "-o", "q"])
        .expect(0, "", &[]);
    place.write("q/WEB.yml", "image: BIG\n");
    let said = "q/WEB.yml: differs from q/web.yml only in capital letters, rename it";
    place
        .run(&["check", "c.yml", "q", "--at", "s"])
        .expect(1, &format!("{said}\n"), &["1 file in q is new"]);
    place
        .run(&["combine", "q", "--into", "c.yml", "--at", "s"])
        .expect(2, "", &[said]);
    assert_eq!(place.read("c.yml"), "s:\n  web:\n    image: a\n");
    // the part itself has another name now
    std::fs::remove_file(place.path("q/web.yml")).unwrap();
    place.run(&["check", "c.yml", "q", "--at", "s"]).expect(
        1,
        "q/web.yml: the file is missing\nq/WEB.yml: differs from q/web.yml only in capital letters, rename it\n",
        &[],
    );
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_away_is_named() {
    use std::os::unix::fs::symlink;
    let place = Workplace::new(&[
        ("project/a.yml", "x: 1\ny: 2\n"),
        ("out/b.yml", "p: 1\n"),
        ("project/in/c.yml", "p: 1\n"),
    ]);
    symlink("../out", place.path("project/services")).unwrap();
    symlink("../out/b.yml", place.path("project/b.yml")).unwrap();
    symlink("in", place.path("project/inside")).unwrap();
    let run = |arguments: &[&str]| {
        let output = place
            .command(arguments)
            .current_dir(place.path("project"))
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let out = place.path("out").canonicalize().unwrap();
    let said = run(&["split", "a.yml", "-o", "services"]);
    assert!(
        said.contains(&format!(
            "note: services leads through a link to {}, the files are there",
            out.display()
        )),
        "{said}"
    );
    let said = run(&["set", "b.yml", "p", "2"]);
    assert!(
        said.contains(&format!(
            "note: b.yml leads through a link to {}/b.yml, the file is there",
            out.display()
        )),
        "{said}"
    );
    assert!(!run(&["set", "inside/c.yml", "p", "2"]).contains("leads through a link"));
}

#[test]
fn combine_overwrites_only_its_own_results() {
    let place = Workplace::new(&[
        ("conf/dev.yml", "port: 1\n"),
        ("conf/prod.yml", "port: 2\n"),
        ("hand.yml", "# by hand\nowner: ada # call her first\n"),
        ("short.yml", "dev:\n  owner: ada\nprod:\n  owner: sam\n"),
        ("notes.txt", "call the bakery\n"),
        ("conf/index.yml", "dev:\n  owner: ada\n"),
    ]);
    let before = place.all();
    for output in ["hand.yml", "short.yml", "notes.txt"] {
        let said = format!("error: {output} exists and is not from ymlio, so it stays as it is");
        let tip = format!("ymlio combine conf/dev.yml conf/prod.yml -o {output} --force overwrites it");
        place
            .run(&["combine", "conf/dev.yml", "conf/prod.yml", "-o", output])
            .expect(2, "", &[&said, &tip]);
        place.run(&["combine", "conf/dev.yml", "conf/prod.yml", output]).expect(
            2,
            "",
            &[&said, "name the output with -o"],
        );
    }
    place.run(&["combine", "conf", "-o", "conf/index.yml"]).expect(
        2,
        "",
        &["conf/index.yml is the output and also one of the inputs"],
    );
    assert_eq!(place.all(), before);

    let more: [&[&str]; 3] = [&[], &["--short-keys"], &["--documents"]];
    for (number, more) in more.into_iter().enumerate() {
        let output = format!("all-{number}.yml");
        let combine = [&["combine", "conf/dev.yml", "conf/prod.yml", "-o", &output], more].concat();
        place.run(&combine).expect(0, "", &[&format!("created {output}")]);
        place.write("conf/dev.yml", &format!("port: 1{number}\n"));
        let trial = place.run(&[&combine[..], &["--dry-run"]].concat());
        assert!(
            trial.code == 0 && trial.output.contains(&format!("port: 1{number}\n")),
            "{}",
            trial.messages
        );
        assert!(!place.read(&output).contains(&format!("port: 1{number}")));
        place
            .run(&combine)
            .expect(0, "", &[&format!("changed {output} (1 line changed")]);
    }
    place
        .run(&["combine", "conf/dev.yml", "conf/prod.yml", "-o", "hand.yml", "--force"])
        .expect(0, "", &["changed hand.yml"]);
}

#[test]
fn combine_with_one_input_says_how_to_name_the_output() {
    let place = Workplace::new(&[("k8s/a.yml", "a: 1\n")]);
    place.run(&["combine", "k8s", "all.yml", "--short-keys"]).expect(
        2,
        "",
        &["did you mean ymlio combine k8s -o all.yml --short-keys"],
    );
    place
        .run(&["combine", "k8s", "--stdout", "--dry-run"])
        .expect(2, "", &["here none is written"]);
    assert_eq!(place.names(), ["k8s/", "k8s/a.yml"]);
}

/// Files that version 0.1 wrote have such keys.
#[test]
fn the_key_of_a_text_is_the_name_of_its_file() {
    let all = "Dockerfile:\n  __RAW: |\n    FROM alpine\nMakefile: {__IMPORT: base.mk}\napp.yml:\n  a: 1\n";
    let place = Workplace::new(&[("all.yml", all), ("base.mk", "a:\n")]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(
        0,
        "",
        &["created out/Dockerfile\ncreated out/Makefile\ncreated out/app.yml\n"],
    );
    place
        .run(&["combine", "out", "--into", "all.yml"])
        .expect(0, "", &["all.yml stays as it is"]);
    place.run(&["combine", "out", "-o", "new.yml"]).expect(0, "", &[]);
    assert!(
        place
            .read("new.yml")
            .starts_with("Dockerfile:\n  __RAW: |\n    FROM alpine\nMakefile:\n")
    );
}

#[test]
fn a_short_key_never_meets_the_key_of_a_text() {
    let place = Workplace::new(&[("two/Dockerfile", "x\n"), ("two/Dockerfile.yml", "a: 1\n")]);
    place.run(&["combine", "two", "--stdout", "--short-keys"]).expect(
        0,
        "Dockerfile:\n  __RAW: |\n    x\nDockerfile.yml:\n  a: 1\n",
        &[],
    );
}

#[test]
fn broken_parts_are_named_as_they_can_be_opened() {
    let place = Workplace::new(&[
        ("all.yml", "a: 1\nb: 2\n"),
        ("parts/a.yml", "x: y: z\n"),
        ("parts/b.yml", "2\n"),
    ]);
    let before = place.all();
    for arguments in [
        vec!["combine", "parts", "--into", "all.yml"],
        vec!["combine", "parts", "--stdout"],
        vec!["check", "all.yml", "parts"],
    ] {
        place.run(&arguments).expect(2, "", &["parts/a.yml:1: "]);
    }
    assert_eq!(place.all(), before);
}

#[cfg(unix)]
#[test]
fn nothing_outside_is_read_or_written() {
    let place = Workplace::new(&[
        ("in/all.yml", "a.txt: {__IMPORT: link.txt}\n"),
        ("secret.txt", "secret"),
        ("parts/b.yml", "1\n"),
        ("in/up.yml", "../a.yml: 1\n"),
        ("b.yml", "a: 1\n"),
        ("outside.yml", "s: 1\n"),
    ]);
    std::os::unix::fs::symlink("../secret.txt", place.path("in/link.txt")).unwrap();
    std::os::unix::fs::symlink("../outside.yml", place.path("parts/a.yml")).unwrap();
    place.run(&["split", "in/all.yml", "-o", "out"]).expect(
        2,
        "",
        &["link.txt", "use --allow-outside if this is right"],
    );
    place
        .run(&["split", "in/up.yml", "-o", "out", "--force"])
        .expect(2, "", &["leads out of the target folder"]);
    place.run(&["check", "b.yml", "parts"]).expect(
        2,
        "",
        &["parts/a.yml is a link that leads out of the folder parts"],
    );
    place
        .run(&["set", "parts", "s", "2"])
        .expect(2, "", &["parts/a.yml is a symbolic link and left out"]);
    place
        .run(&["set", "parts/*.yml", "s", "2"])
        .expect(2, "", &["parts/a.yml is a symbolic link and left out"]);
    assert_eq!(place.read("outside.yml"), "s: 1\n");
    assert!(!place.path("out").exists());
    place
        .run(&["split", "in/all.yml", "-o", "out", "--allow-outside"])
        .expect(0, "", &[]);
    assert_eq!(place.read("out/a.txt"), "secret");
}

#[test]
fn answers_for_programs_are_json() {
    let place = Workplace::new(&[
        ("old.yml", "a: 1\nb: [1, 2]\ngone: \"x\"\n"),
        ("new.yml", "a: 2\nb: [1, 2]\nnew: y\n"),
        ("parts/a.yml", "5\n"),
        ("parts/c.yml", "1\n"),
    ]);
    place.run(&["diff", "old.yml", "new.yml", "--format", "json"]).expect(
        1,
        "{\n  \"complete\": true,\n  \"differences\": [\n    {\"change\": \"changed\", \"path\": \"a\", \"old\": \"1\", \"old_line\": 1, \
         \"new\": \"2\", \"new_line\": 1},\n    {\"change\": \"removed\", \"path\": \"gone\", \"old\": \"x\", \"old_line\": 3},\n    \
         {\"change\": \"added\", \"path\": \"new\", \"new\": \"y\", \"new_line\": 3}\n  ]\n}\n",
        &[],
    );
    place.run(&["diff", "old.yml", "old.yml", "--format=json"]).expect(
        0,
        "{\n  \"complete\": true,\n  \"differences\": []\n}\n",
        &["no difference"],
    );
    place.run(&["diff", "old.yml", "new.yml", "--format", "xml"]).expect(
        2,
        "",
        &["--format is text or json, not \"xml\""],
    );
    place.run(&["check", "new.yml", "parts", "--format", "json"]).expect(
        1,
        "{\n  \"fits\": false,\n  \"parts\": 3,\n  \"problems\": [\n    {\n      \"file\": \"parts/a.yml\",\n      \"problem\": \"different\",\n      \
         \"differences\": [\n        {\"change\": \"changed\", \"path\": \"\", \"old\": \"2\", \"old_line\": 1, \"new\": \"5\", \"new_line\": 1}\n      ]\n    },\n    \
         {\n      \"file\": \"parts/b.yml\",\n      \"problem\": \"missing\"\n    },\n    {\n      \"file\": \"parts/new.yml\",\n      \"problem\": \"missing\"\n    },\n    \
         {\n      \"file\": \"parts/c.yml\",\n      \"problem\": \"new\"\n    }\n  ]\n}\n",
        &[],
    );
    place.run(&["split", "new.yml", "-o", "parts", "--only", "a", "b", "--force", "-n", "--format", "json"]).expect(
        0,
        "{\n  \"files\": [\n    {\n      \"file\": \"parts/a.yml\",\n      \"action\": \"overwrite\",\n      \"document\": 1,\n      \"path\": \"a\",\n      \
         \"line\": 1\n    },\n    {\n      \"file\": \"parts/b.yml\",\n      \"action\": \"create\",\n      \"document\": 1,\n      \"path\": \"b\",\n      \"line\": 2\n    }\n  ]\n}\n",
        &[],
    );
    place
        .run(&["split", "new.yml", "--format", "json"])
        .expect(2, "", &["--format needs --dry-run"]);
}

#[test]
fn lint_names_each_file_once_and_goes_on_after_a_missing_one() {
    let place = Workplace::new(&[
        ("conf/traps.yml", "a: no\n"),
        ("conf/fine.yaml", "a: 1\n"),
        ("conf/note.txt", "a: no\n"),
        ("chart.yaml", "{{ if x }}\na: 1\n{{ end }}\n"),
    ]);
    let finding = place.run(&["lint", "conf"]);
    finding.expect(1, &finding.output, &["1 finding in 1 of 2 files"]);
    assert!(finding.output.starts_with("conf/traps.yml:1:4: ") && finding.output.ends_with(" (boolean-word)\n"));
    place.run(&["lint", "conf/*.yml", "conf", "nothing.yml"]).expect(
        2,
        &finding.output,
        &["there is no file nothing.yml"],
    );
    place.run(&["lint", "chart.yaml"]).expect(
        0,
        "",
        &["chart.yaml: template, not checked (line 2", "no findings in 0 files"],
    );
    place
        .run(&["lint", "conf", "--ignore", "lost-zero,boolean-word"])
        .expect(0, "", &["no findings in 2 files"]);
    place
        .run(&["lint", "conf", "--ignore", "boolean"])
        .expect(2, "", &["--ignore: there is no rule \"boolean\""]);
    place.run(&["lint", "conf", "--format", "xml"]).expect(
        2,
        "",
        &["--format is text, json, github or sarif, not \"xml\""],
    );
    assert!(
        place
            .run(&["lint", "conf", "--format", "sarif"])
            .output
            .contains("\"version\": \"2.1.0\"")
    );
}

/// The finding names the cause already, and a text that was never YAML needs no advice about colons.
#[test]
fn lint_says_each_cause_once() {
    let place = Workplace::new(&[
        ("tab.yml", "a:\n\tb: 1\n\tc: 2\n"),
        ("dash.yml", "ports:\n  -name: web\n   port: 80\n"),
        (
            "server.log.yml",
            "2026-12-20 07:00:01 [INFO] server started on port 80\n2026-12-20 07:00:02 [WARN] slow answer: 3 s\n\
             2026-12-20 07:00:03 [ERROR] gone\n",
        ),
    ]);
    let tab = place.run(&["lint", "tab.yml"]);
    let finding = "tab.yml:2:1: This is not valid YAML: a tab is used for the indentation. Use spaces, YAML does not allow tabs here. (syntax)\n";
    let repair = "tab.yml:2: possible repair: write spaces and no tab\n  - 2 | \tb: 1\n  - 3 | \tc: 2\n  + 2 |   b: 1\n  + 3 |   c: 2\n\n  \
                  With this change the file can be read. Nothing was written.\n\n1 finding in 1 file\n";
    tab.expect(1, finding, &[]);
    assert_eq!(tab.messages, repair);
    let log = place.run(&["lint", "server.log.yml"]);
    let finding = "server.log.yml:1:1: This is no YAML, it looks like a log or the output of a program. Check the name of the file, or \
                   leave it out. (syntax)\n";
    log.expect(1, finding, &[]);
    assert_eq!(log.messages, "1 finding in 1 file\n");
    // the finding names another line, so here the cause is new
    let dash = place.run(&["lint", "dash.yml"]);
    assert!(dash.output.starts_with("dash.yml:3:"), "{}", dash.output);
    dash.expect(
        1,
        &dash.output,
        &["dash.yml:2: a space is missing after the dash of \"-name: web\"\n  possible repair: "],
    );
    assert!(!dash.messages.contains("Reading stopped"), "{}", dash.messages);
    for format in ["json", "sarif", "github"] {
        let ran = place.run(&["lint", "server.log.yml", "--format", format]);
        assert_eq!(ran.output.matches("it looks like a log").count(), 1, "{}", ran.output);
    }
}

/// Git calls the program with seven words, and a difference must not stop it.
#[cfg(unix)]
#[test]
fn git_shows_differences_in_meaning() {
    use std::process::Command;
    let place = Workplace::new(&[
        (".gitattributes", "*.yml diff=ymlio\n"),
        ("a.yml", "a: 1\nb: 2\n"),
        ("b.yml", "x: 1\n"),
    ]);
    let git = |arguments: &[&str]| {
        let run = Command::new("git")
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args([
                "-c",
                &format!("diff.ymlio.command='{}' diff", env!("CARGO_BIN_EXE_ymlio")),
            ])
            .args(arguments)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_PAGER", "cat")
            .current_dir(place.path(""))
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    place.write("a.yml", "b: 2 # two\na: 5\n");
    place.write("b.yml", "\"x\": 1\n");
    assert_eq!(
        git(&["diff"]),
        "ymlio diff a.yml\n~ a: 1 -> 5\nymlio diff b.yml\n  only the layout or comments are different\n"
    );
}

#[cfg(unix)]
#[test]
fn a_stopped_split_changes_nothing() {
    use std::process::Stdio;
    for count in [4000, 16000, 64000] {
        let text: String = (0..count).map(|number| format!("key{number}: {number}\n")).collect();
        let place = Workplace::new(&[("all.yml", &text)]);
        let mut command = place.command(&["split", "all.yml", "-o", "out"]);
        let child = command.stderr(Stdio::piped()).spawn().unwrap();
        while !place.path("out").exists() {
            std::thread::yield_now();
        }
        let stopped = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap();
        let output = child.wait_with_output().unwrap();
        if output.status.success() || !stopped.success() {
            continue;
        }
        let messages = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            output.status.code() == Some(2) && messages.contains("stopped, nothing was changed"),
            "{messages}"
        );
        assert_eq!(place.names(), ["all.yml"]);
        return;
    }
    panic!("the program was always faster than the signal");
}

/// Kills a run in the middle of writing. The files hold `a: 1`, and the killed run wanted 777 there.
#[cfg(test)]
#[cfg(unix)]
fn killed_in_the_middle(start: &[&str]) -> Workplace {
    use std::process::Stdio;
    for count in [300, 1200, 4800] {
        let place = Workplace::new(&[]);
        let name = |number| format!("v/{}f{number:04}.yml", if number % 2 == 1 { "sub/" } else { "" });
        for number in 0..count {
            place.write(&name(number), "a: 1 # keep\nb: 2\n");
        }
        let first = place.path(&name(0));
        let mut command = place.command(start);
        let mut child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        while std::fs::read_to_string(&first).unwrap().starts_with("a: 1") && child.try_wait().unwrap().is_none() {
            std::thread::yield_now();
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let is_left = place.path("v/.ymlio-unfinished").exists();
        if is_left && place.all().values().any(|text| text.starts_with("a: 1")) {
            return place;
        }
    }
    panic!("the program was always faster than the kill");
}

#[cfg(unix)]
#[test]
fn the_same_command_after_a_kill_changes_all_files() {
    let set = ["set", "v/**/*.yml", "a", "777"];
    let place = killed_in_the_middle(&set);
    let ran = place.run(&set);
    ran.expect(0, "", &["its changes are taken back: v/f0000.yml", " values in "]);
    assert!(!ran.messages.contains("are so already"), "{}", ran.messages);
    let all = place.all();
    let texts: Vec<_> = all.iter().filter(|(name, _)| !name.ends_with('/')).collect();
    assert!(
        texts.len() >= 300 && texts.iter().all(|(_, text)| *text == "a: 777 # keep\nb: 2\n"),
        "{texts:?}"
    );

    let place = killed_in_the_middle(&set);
    place.run(&["set", "v/f0000.yml", "a", "777"]).expect(
        0,
        "",
        &["its changes are taken back", "changed v/f0000.yml"],
    );
    assert!(!place.path("v/.ymlio-unfinished").exists());
}

#[cfg(unix)]
#[test]
fn whoever_reads_after_a_kill_hears_of_it_once() {
    let place = killed_in_the_middle(&["set", "v/**/*.yml", "a", "777"]);
    let before = place.all();
    let note = "note: a run of ymlio was stopped in the middle of writing into v, so some files there are new";
    for arguments in [
        vec!["get", "v/f0000.yml", "a"],
        vec!["lint", "v"],
        vec!["diff", "v/f0000.yml", "v/sub/f0001.yml"],
        vec!["paths", "v/sub/f0001.yml"],
        vec!["set", "v/*.yml", "b", "3", "--dry-run"],
    ] {
        let ran = place.run(&arguments);
        assert_eq!(ran.messages.matches(note).count(), 1, "{arguments:?}: {}", ran.messages);
    }
    assert_eq!(place.all(), before);
    // the notes are one folder higher here
    place.run(&["set", "v/sub/f0001.yml", "b", "3"]).expect(
        0,
        "",
        &["its changes are taken back", "changed v/sub/f0001.yml"],
    );
    assert_eq!(place.read("v/f0000.yml"), "a: 1 # keep\nb: 2\n");
}

/// They promise that nothing is written.
#[cfg(unix)]
#[test]
fn check_and_a_trial_never_repair_a_folder() {
    let place = killed_in_the_middle(&["set", "v/**/*.yml", "a", "777"]);
    place.write("all.yml", "f0000.yml:\n  a: 1 # keep\n  b: 2\n");
    let before = place.all();
    let note = "a run of ymlio was stopped in the middle of writing into v, so some files there are new";
    for arguments in [
        vec!["check", "all.yml", "v"],
        vec!["combine", "v", "-o", "new.yml", "--dry-run"],
        vec!["combine", "v", "--into", "all.yml", "--dry-run"],
    ] {
        let ran = place.run(&arguments);
        assert_eq!(ran.messages.matches(note).count(), 1, "{arguments:?}: {}", ran.messages);
        assert_eq!(place.all(), before, "{arguments:?}");
    }
    place
        .run(&["combine", "v", "--into", "all.yml"])
        .expect(0, "", &["its changes are taken back"]);
    assert_eq!(place.read("v/f0000.yml"), "a: 1 # keep\nb: 2\n");
    assert!(place.read("all.yml").starts_with("f0000.yml:\n  a: 1 # keep\n  b: 2\n"));
}

/// A repository can hold the notes of a stopped run too.
#[test]
fn notes_that_come_with_a_repository_change_nothing() {
    let header = "# This file is from ymlio. If no ymlio is running, one was stopped in the middle: the next run in this \
                  folder repairs it.\nymlio run 1\nstate back   \nrun 0123456789abcdef\n";
    // the length and the FNV-1a of "x\n"
    let notes = format!("{header}file\t0\t-\t2:08f0de07b58d2b17\t.env\nproof 0123456789abcdef\n");
    let place = Workplace::new(&[("a.yml", "a: 1\n"), (".env", "x\n"), (".ymlio-unfinished", &notes)]);
    let before = place.all();
    for arguments in [
        vec!["set", "a.yml", "a", "2"],
        vec!["split", "a.yml", "--name", "{key}.txt.yml"],
    ] {
        place.run(&arguments).expect(
            2,
            "",
            &["you did not write it on this computer", "remove it and all files"],
        );
        assert_eq!(place.all(), before);
    }
    place.run(&["get", "a.yml", "a"]).expect(0, "1\n", &[]);
}

#[cfg(unix)]
#[test]
fn a_wrong_file_among_many_is_never_called_empty() {
    let twice = "kind: D\nspec:\n  replicas: 1\nspec:\n  replicas: 2\n";
    let place = Workplace::new(&[("k/a.yml", "kind: D\nspec:\n  replicas: 1\n"), ("k/b.yml", twice)]);
    let before = place.all();
    let said = [
        "nothing was written, because of 1 file",
        "error: k/b.yml: the key spec is there twice, on line 2 and on line 4",
    ];
    place
        .run(&["set", "k/*.yml", "spec.replicas", "3"])
        .expect(2, "", &said);
    place.run(&["delete", "k", "spec.replicas"]).expect(2, "", &said);
    place.write("k/b.yml", &twice.replacen("spec", "kind", 1));
    place
        .run(&["set", "k", "spec.replicas", "3", "--where", "kind=D"])
        .expect(
            2,
            "",
            &["error: k/b.yml: the key kind is there twice, on line 1 and on line 2"],
        );
    place.write("k/b.yml", twice);
    assert_eq!(place.all(), before);
    let items = "l: [{n: w, v: 1}]\n---\nl: [{n: w, v: 1}, {n: w, v: 2}]\n";
    place.write("k/c.yml", items);
    place
        .run(&["set", "k/c.yml", "l[n=w].v", "3", "--all-documents"])
        .expect(2, "", &["2 items have this n"]);
}

/// Whoever reads a folder first takes back what a killed run has left there.
#[cfg(unix)]
#[test]
fn a_killed_split_is_repaired_before_the_parts_are_read() {
    use std::process::Stdio;
    for count in [2000, 8000, 32000, 64000] {
        let text: String = (0..count).map(|number| format!("key{number}: {number}\n")).collect();
        let place = Workplace::new(&[("all.yml", &text), ("out/mine.txt", "x\n")]);
        let mut command = place.command(&["split", "all.yml", "-o", "out"]);
        let mut child = command.stderr(Stdio::null()).spawn().unwrap();
        // the first part is there, and many others are not
        while !place.path("out/key0.yml").exists() && child.try_wait().unwrap().is_none() {
            std::thread::yield_now();
        }
        child.kill().unwrap();
        child.wait().unwrap();
        if !place.path("out/.ymlio-unfinished").exists() {
            continue;
        }
        let ran = place.run(&["combine", "out", "--stdout"]);
        ran.expect(0, "mine.txt:\n  __RAW: |\n    x\n", &["a run of ymlio was stopped"]);
        assert_eq!(place.names(), ["all.yml", "out/", "out/mine.txt"]);
        return;
    }
    panic!("the program was always faster than the kill");
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_part_does_not_block() {
    let place = Workplace::new(&[("all.yml", "a: 1\nb: 2\n"), ("parts/b.yml", "2\n")]);
    let made = std::process::Command::new("mkfifo")
        .arg(place.path("parts/a.yml"))
        .status()
        .unwrap();
    assert!(made.success());
    place
        .run(&["check", "all.yml", "parts"])
        .expect(2, "", &["parts/a.yml cannot be read: this is no normal file"]);
}
