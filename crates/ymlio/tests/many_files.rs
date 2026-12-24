//! One change in all files of a folder or a pattern.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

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
    let list = "k8s/deep/mail.yaml:4  spec.replicas  changed\nk8s/shop.yml:4        spec.replicas  changed\n";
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

#[test]
fn a_value_is_only_so_already_if_all_of_it_is_the_same() {
    let image = "123456789012.dkr.ecr.eu-central-1.amazonaws.com/platform/webshop";
    let text = format!("image: {image}:1.4.2\nscript: |\n  a\n    b\nn: &n 1\nm: *n\n");
    let place = Workplace::new(&[("k/a.yml", &text), ("k/b.yml", &text)]);
    let (old, new) = (format!("{image}:1.4.2"), format!("{image}:1.4.3"));
    place
        .run(&["set", "k/*.yml", "image", &old])
        .expect(0, "", &["0 values in 0 files changed, 2 are so already"]);
    let list = "k/a.yml:1  image  …latform/webshop:1.4.2 -> …latform/webshop:1.4.3\n\
                k/b.yml:1  image  …latform/webshop:1.4.2 -> …latform/webshop:1.4.3\n";
    place.run(&["set", "k", "image", &new, "--dry-run"]).expect(
        0,
        list,
        &["2 values in 2 files would change. Nothing was written."],
    );
    for (path, value, shown) in [
        ("script", "a\nb\n", "k/a.yml:2  script  | a b, with other blanks\n"),
        ("m", "1", "k/a.yml:6  m  1, written in another way\n"),
    ] {
        let ran = place.run(&["set", "k", path, value, "-n"]);
        assert!(ran.output.starts_with(shown), "{}", ran.output);
    }
    place.run(&["set", "k/*.yml", "image", &new]).expect(
        0,
        "",
        &["k/a.yml:1  image  changed\nk/b.yml:1  image  changed\n2 values in 2 files changed\n"],
    );
    let text = text.replace(&old, &new);
    assert_eq!(place.read("k/a.yml"), text);
    place
        .run(&["set", "k", "script", "a\nb\n"])
        .expect(0, "", &["k/a.yml:2  script  changed\n"]);
    let text = text.replace("    b", "  b");
    assert_eq!(place.read("k/b.yml"), text);
    place
        .run(&["set", "k", "m", "1"])
        .expect(0, "", &["k/a.yml:6  m  changed\n"]);
    assert_eq!(place.read("k/b.yml"), text.replace("*n", "1"));
}

#[test]
fn a_note_names_its_file() {
    let place = Workplace::new(&[
        ("k8s/a.yml", "version: \"3.8\"\n"),
        ("k8s/b.yml", "x: 1\nversion: 3.8\n"),
    ]);
    let ran = place.run(&["set", "k8s", "version", "3.10"]);
    ran.expect(
        0,
        "",
        &[
            "note: k8s/a.yml: line 1: the old value is a text, so 3.10 is written as a text too, use --yaml",
            "note: k8s/b.yml: line 2: 3.10 is read as the number 3.1, use --text",
        ],
    );
    assert_eq!(place.read("k8s/a.yml"), "version: \"3.10\"\n");
    assert_eq!(place.read("k8s/b.yml"), "x: 1\nversion: 3.10\n");
}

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
            "k8s/shop.yml:6  spec.containers[0].image  changed\n",
            "1 file has no such value",
        ],
    );
    assert_eq!(place.read("k8s/shop.yml"), SHOP.replace("1.27", "1.29"));
    place
        .run(&["set", "k8s/*.yml", "spec.containers[+]", "{name: new}"])
        .expect(0, "", &["spec.containers[2]  new\n"]);
    assert!(
        place
            .read("k8s/shop.yml")
            .ends_with("image: fluent}\n    - {name: new}\n")
    );
    place
        .run(&["delete", "k8s", "spec.containers[name=log]"])
        .expect(0, "", &["spec.containers[1]  removed\n"]);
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
fn an_alias_needs_its_anchor_in_every_file() {
    let files = [
        ("k/a.yml", "a: &x 1\nb: 2\n"),
        ("k/b.yml", "b: 2\n"),
        ("k/c.yml", "b: text\n"),
    ];
    let place = Workplace::new(&files);
    let before = place.all();
    place.run(&["set", "k", "b", "*x"]).expect(
        2,
        "",
        &[
            "nothing was written, because of 1 file",
            "k/b.yml: b cannot be set: the alias \"*x\" has no anchor before it",
            "--text writes it as a text, otherwise check the name",
        ],
    );
    assert_eq!(place.all(), before);
    place
        .run(&["set", "k/[ac].yml", "b", "*x"])
        .expect(0, "", &["2 values in 2 files changed"]);
    assert_eq!(place.read("k/a.yml"), "a: &x 1\nb: *x\n");
    assert_eq!(place.read("k/c.yml"), "b: \"*x\"\n");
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
            vec!["none of the 3 files has nothing.here"],
        ),
        (
            vec!["set", "k8s", "spec.replicas", "1", "--where", "kind=Pod"],
            vec!["none of the 3 files has a document with kind=Pod"],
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
            vec!["no file matches the pattern k8s/*.x"],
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
            &["k8s/chart.yaml is a template and is left out"],
        );
    // this one is not even readable as a template
    place.write(
        "k8s/chart.yaml",
        "apiVersion: autoscaling/{{ if .x -}}\nv2\n{{- else -}}\nv1\n{{- end }}\nkind: Deployment\n",
    );
    place
        .run(&["set", "k8s", "spec.replicas", "5", "--where", "kind=Deployment", "-n"])
        .expect(
            0,
            "k8s/deep/mail.yaml:4  spec.replicas  2 -> 5\nk8s/shop.yml:4        spec.replicas  1 -> 5\n",
            &["k8s/chart.yaml is a template and is left out"],
        );
    place.write("tasks/a.yml", "- become: true\n- become: true\n");
    place.write("tasks/b.yml", "- become: true\n- image: {{ .Values.image }}\n");
    place
        .run(&["set", "tasks", "[*].become", "{{ use_root }}"])
        .expect(0, "", &["tasks/a.yml: lines 1, 2: {{ use_root }} gets quotes, because many programs refuse the file without them, use --yaml to leave them out\n"]);
    assert_eq!(
        place.read("tasks/a.yml"),
        "- become: \"{{ use_root }}\"\n- become: \"{{ use_root }}\"\n"
    );
    assert_eq!(
        place.read("tasks/b.yml"),
        "- become: {{ use_root }}\n- image: {{ .Values.image }}\n"
    );
    place.write("k8s/chart.yaml", "a: \"{{ .x }}\"\nb: \"c\nd: 1\n");
    place
        .run(&["set", "k8s", "spec.replicas", "5", "--where", "kind=Deployment", "-n"])
        .expect(2, "", &["nothing was written, because of 1 file"]);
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
        .expect(0, "", &["other/none.yml:3  spec.replicas  new\n"]);
    assert_eq!(place.read("other/none.yml"), "kind: Deployment\nspec:\n  replicas: 5\n");
}

#[test]
fn a_path_that_none_of_the_files_has_stops_every_change() {
    let place = Workplace::new(&[
        ("k/a.yml", "kind: A\nspec:\n  replicas: 1\n"),
        ("k/b.yml", "kind: A\nspec:\n  replicas: 1\n---\nkind: B\nport: 1\n"),
    ]);
    let before = place.all();
    let missing = "none of the 2 files has spec.replcas\n";
    for (arguments, message) in [
        (vec!["set", "k", "spec.replicas", "3", "spec.replcas", "4"], missing),
        (vec!["set", "k", "spec.replcas", "4", "spec.replicas", "1"], missing),
        (
            vec!["set", "k", "spec.replicas", "3", "spec.replcas", "4", "--all-documents"],
            missing,
        ),
        (vec!["delete", "k", "spec.replicas", "spec.replcas"], missing),
        (
            vec![
                "set",
                "k",
                "spec.replicas",
                "3",
                "spec.replcas",
                "4",
                "--where",
                "kind=A",
            ],
            "did you mean ymlio set k spec.replicas 3 spec.replicas 4 --where kind=A",
        ),
    ] {
        place.run(&arguments).expect(2, "", &[message]);
        assert_eq!(place.all(), before, "{arguments:?}");
    }
    place
        .run(&["set", "k", "spec.replicas", "3", "port", "2"])
        .expect(0, "", &["3 values in 2 files changed"]);
}

#[cfg(unix)]
#[test]
fn a_wrong_file_among_many_is_never_called_empty() {
    let twice = "kind: D\nspec:\n  replicas: 1\nspec:\n  replicas: 2\n";
    let place = Workplace::new(&[("k/a.yml", "kind: D\nspec:\n  replicas: 1\n"), ("k/b.yml", twice)]);
    let before = place.all();
    let said = [
        "nothing was written, because of 1 file",
        "error: k/b.yml: the key spec appears twice, on line 2 and on line 4",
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
            &["error: k/b.yml: the key kind appears twice, on line 1 and on line 2"],
        );
    place.write("k/b.yml", twice);
    assert_eq!(place.all(), before);
    let items = "l: [{n: w, v: 1}]\n---\nl: [{n: w, v: 1}, {n: w, v: 2}]\n";
    place.write("k/c.yml", items);
    place
        .run(&["set", "k/c.yml", "l[n=w].v", "3", "--all-documents"])
        .expect(2, "", &["2 items have this n"]);
}

/// Before, the entries of such a folder were missing in the result without a word.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_opened_stops_every_change() {
    use std::os::unix::fs::PermissionsExt;
    let place = Workplace::new(&[("v/a.yml", "a: 1\n"), ("v/closed/deep/b.yml", "a: 1\n")]);
    place.run(&["combine", "v/**/*.yml", "-o", "all.yml"]).says(0, &[]);
    let before = place.all();
    let set = |mode| {
        let folder = place.path("v/closed");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set(0o000);
    // root may open everything
    let is_open = std::fs::read_dir(place.path("v/closed")).is_ok();
    let words = [
        "v",
        "v/closed",
        "v/*",
        "v/**",
        "v/**/*.yml",
        "v/*/*/*.yml",
        "v/*/deep/*.yml",
    ];
    let mut answers = Vec::new();
    for word in words {
        for command in [
            vec!["set", word, "a", "2"],
            vec!["delete", word, "a"],
            vec!["combine", word, "-o", "all.yml"],
        ] {
            answers.push((command.clone(), place.run(&command)));
        }
    }
    answers.push((vec!["check"], place.run(&["check", "all.yml", "v/closed"])));
    set(0o755);
    if is_open {
        return;
    }
    for (command, ran) in answers {
        assert_eq!(
            (ran.code, ran.messages.as_str()),
            (2, "error: no permission to read the folder v/closed\n"),
            "{command:?}"
        );
    }
    assert_eq!(place.all(), before);
}

#[cfg(target_os = "linux")]
#[test]
fn only_a_name_that_matters_has_to_be_text() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let place = Workplace::new(&[("k/a.yml", "a: 1\n")]);
    let odd = |name: &[u8]| place.path("k").join(OsStr::from_bytes(name));
    std::fs::write(odd(b"caf\xe9.txt"), "a: 1\n").unwrap();
    place
        .run(&["set", "k", "a", "2"])
        .expect(0, "", &["1 value in 1 file changed"]);
    place
        .run(&["set", "k/*", "a", "3"])
        .expect(0, "", &["1 value in 1 file changed"]);
    place
        .run(&["combine", "k/*", "--stdout"])
        .expect(2, "", &["its name is not UTF-8 text"]);
    std::fs::write(odd(b"caf\xe9.yml"), "a: 1\n").unwrap();
    for word in ["k", "k/*.yml", "**/*.yml"] {
        place
            .run(&["set", word, "a", "4"])
            .expect(2, "", &[".yml cannot be read: its name is not UTF-8 text"]);
    }
    assert_eq!(place.read("k/a.yml"), "a: 3\n");
}

#[test]
fn create_for_several_files_needs_a_condition() {
    let place = Workplace::new(&[("k/a.yml", "kind: A\n"), ("k/b.yml", "kind: B\nx: 1\n")]);
    let before = place.all();
    let said = [
        "--create needs --where or a [*] for several files",
        "such as ymlio set k x 1 --create --where kind=Deployment",
    ];
    place.run(&["set", "k", "x", "1", "--create"]).expect(2, "", &said);
    place
        .run(&["set", "k/*.yml", "x", "1", "--create", "--all-documents"])
        .expect(2, "", &said[..1]);
    assert_eq!(place.all(), before);
}

#[test]
fn a_folder_with_the_name_of_a_file_brings_each_file_once() {
    let files = ["f/a.yml", "f/x.yml/a.yml", "f/x.yml/b.yaml", "f/x.yml/y.yml/c.yml"];
    let place = Workplace::new(&files.map(|name| (name, "k: 1\n")));
    let all: String = files.iter().map(|name| format!("{name}:1\tk\n")).collect();
    let pattern = "f/**/*.yml";
    place.run(&["get", "--path", pattern, "k"]).expect(0, &all, &[]);
    let set = place.run(&["set", pattern, "k", "2"]);
    set.expect(0, "", &["4 values in 4 files changed"]);
    assert!(files.iter().all(|name| place.read(name) == "k: 2\n"));
    let delete = place.run(&["delete", pattern, "k"]);
    delete.expect(0, "", &["4 values in 4 files changed"]);
}
