//! `set` and `delete` with `[*]`, `[**]`, `--where` and `--without`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const COMPOSE: &str = "services:\n  web:\n    image: nginx:1.27 # the page\n    restart: unless-stopped\n\n  \
                       worker:\n    build: . # no image\n\n  db:\n    image: postgres:17\n    restart: \"no\"\n";
const SHOP: &str = "kind: Deployment\nmetadata:\n  name: web\nspec:\n  initContainers:\n    - {name: wait, image: busybox}\n  \
                    containers:\n    - name: web\n      image: nginx:1.27\n    - name: log\n      image: fluent:1\n---\nkind: Service\nmetadata:\n  \
                    name: web\n";
const BACKUP: &str = "kind: CronJob\nmetadata:\n  name: backup\nspec:\n  jobTemplate:\n    spec:\n      containers:\n        \
                      - name: backup\n          image: nginx:1.27\n        - {name: log, image: fluent:1}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("empty.yml", "services:\n"),
        ("k8s/backup.yml", BACKUP),
        ("k8s/shop.yml", SHOP),
    ])
}

const EVERY: &str = "services[*].restart";

#[test]
fn every_entry_gets_the_value() {
    let place = place();
    let set = ["set", "compose.yml", EVERY, "always"];
    let before = place.all();
    let shown = place.run(&[&set[..], &["--dry-run"]].concat());
    shown.says(
        0,
        &["dry run, nothing was written (2 lines changed, 1 added, 9 stay exactly as they are)\n"],
    );
    assert!(shown.output.starts_with("--- compose.yml\n+++ compose.yml (changed)\n"));
    assert_eq!(place.all(), before);
    place.run(&set).expect(
        0,
        "",
        &["compose.yml:4   services.web.restart     changed\n\
           compose.yml:8   services.worker.restart  new\n\
           compose.yml:12  services.db.restart      changed\n\
           changed compose.yml (2 lines changed, 1 added, 9 stay exactly as they are)\n"],
    );
    let expected = COMPOSE
        .replace("unless-stopped", "always")
        .replace("build: . # no image\n", "build: . # no image\n    restart: always\n")
        .replace("\"no\"", "\"always\"");
    assert_eq!(place.read("compose.yml"), expected);
    place
        .run(&set)
        .expect(0, "", &["compose.yml stays as it is, nothing is different\n"]);
    assert_eq!(place.read("compose.yml"), expected);
    let changed = place.run_with(COMPOSE, &["set", "-", EVERY, "always"]);
    changed.expect(0, &expected, &["standard input:4   services.web.restart     changed\n"]);
}

#[test]
fn without_changes_only_what_is_left() {
    for (arguments, old, new) in [
        (
            vec!["set", EVERY, "always", "--without", EVERY],
            "# no image\n",
            "# no image\n    restart: always\n",
        ),
        (
            vec![
                "set",
                "services[*].image",
                "nginx:1.29",
                "--where",
                "services[*].image=nginx:1.27",
            ],
            "nginx:1.27",
            "nginx:1.29",
        ),
        (
            vec!["set", EVERY, "always", "--where", "services[*].restart=no"],
            "\"no\"",
            "\"always\"",
        ),
        (
            vec!["delete", EVERY, "--without", "services[*].restart=no"],
            "    restart: unless-stopped\n",
            "",
        ),
        (
            vec!["set", "version", "4", "--without", "version"],
            "\"no\"\n",
            "\"no\"\nversion: 4\n",
        ),
        (
            vec!["set", "services.web.restart", "x", "--where", "services[*].build=."],
            "unless-stopped",
            "x",
        ),
    ] {
        let place = place();
        let arguments = [&arguments[..1], &["compose.yml"], &arguments[1..]].concat();
        place.run(&arguments).says(0, &["changed compose.yml ("]);
        assert_eq!(place.read("compose.yml"), COMPOSE.replace(old, new), "{arguments:?}");
    }
    let place = place();
    let before = place.all();
    for arguments in [
        vec!["set", "compose.yml", "services[*].image", "x", "--without", "services"],
        vec![
            "set",
            "compose.yml",
            "services.web.image",
            "x",
            "--without",
            "services.web.image",
        ],
        vec!["delete", "compose.yml", EVERY, "--without", EVERY],
        vec!["set", "empty.yml", EVERY, "always", "--without", EVERY],
        vec!["set", "compose.yml:4", "x", "--without", "services"],
        vec![
            "set",
            "k8s/shop.yml",
            "spec.containers",
            "[]",
            "--without",
            "kind=Deployment",
        ],
    ] {
        place
            .run(&arguments)
            .expect(0, "", &["yml stays as it is, nothing is different\n"]);
    }
    for arguments in [
        vec!["set", "k8s", "[**].image", "x", "--without", "metadata.name"],
        vec!["set", "k8s", "metadata.name", "x", "--without", "metadata.name"],
        vec!["delete", "k8s", "metadata.name", "--without", "kind"],
    ] {
        place.run(&arguments).expect(0, "", &["nothing to change in 2 files\n"]);
    }
    assert_eq!(place.all(), before);
}

#[test]
fn a_folder_changes_at_any_depth() {
    let place = place();
    let set = ["set", "k8s", "[**].containers[name=log].image", "fluent:2"];
    let list = "k8s/backup.yml:10  spec.jobTemplate.spec.containers[1].image  fluent:1 -> fluent:2\n\
                k8s/shop.yml:11    spec.containers[1].image                   fluent:1 -> fluent:2\n";
    place.run(&[&set[..], &["--dry-run"]].concat()).expect(
        0,
        list,
        &["2 values in 2 files would change. Nothing was written.\n"],
    );
    let list = list.replace("fluent:1 -> fluent:2", "changed");
    place
        .run(&set)
        .expect(0, "", &[&format!("{list}2 values in 2 files changed\n")]);
    assert_eq!(place.read("k8s/shop.yml"), SHOP.replace("fluent:1", "fluent:2"));
    assert_eq!(place.read("k8s/backup.yml"), BACKUP.replace("fluent:1", "fluent:2"));
    place
        .run(&set)
        .expect(0, "", &["0 values in 0 files changed, 2 are so already\n"]);
    place
        .run(&[
            "set",
            "k8s",
            "[**].image",
            "nginx:1.29",
            "--where",
            "[**].image=nginx:1.27",
        ])
        .says(0, &["2 values in 2 files changed\n"]);
    place
        .run(&[
            "delete",
            "k8s",
            "[**].containers[*].image",
            "--where",
            "kind=Deployment",
        ])
        .says(0, &["2 values in 1 file changed, 1 file has nothing to change\n"]);
    assert_eq!(place.read("k8s/shop.yml").matches("image").count(), 1);
}

#[test]
fn a_folder_gets_new_keys_only_with_create() {
    let place = place();
    let before = place.all();
    let key = "[**].containers[*].pull";
    for (more, message, tip) in [
        (
            vec![],
            "none of the 4 entries at [**].containers[*] has [**].containers[*].pull",
            "",
        ),
        (
            vec!["--without", key],
            "4 entries lack [**].containers[*].pull, and only --create adds it in several files",
            " --without '[**].containers[*].pull'",
        ),
    ] {
        let tip = format!("ymlio set k8s '{key}' Always{tip} --create adds it\n");
        place.run(&[&["set", "k8s", key, "Always"], &more[..]].concat()).expect(
            2,
            "",
            &[&format!("error: {message}\n"), &tip],
        );
    }
    let missing = ["set", "k8s", "spec.replicas", "2", "--without", "spec.replicas"];
    place.run(&missing).expect(
        2,
        "",
        &["error: 3 documents lack spec.replicas, and only --create adds it in several files\n"],
    );
    assert_eq!(place.all(), before);
    place
        .run(&["set", "k8s", key, "Always", "--create"])
        .says(0, &["  new\n", "4 values in 2 files changed\n"]);
    let after = place.all();
    place
        .run(&["set", "k8s", key, "Never", "--create", "--without", key])
        .says(0, &["nothing to change in 2 files\n"]);
    assert_eq!(place.all(), after);
    place.write("k8s/one.yml", "containers: [{image: x, pull: Never}, {image: y}]\n");
    place.run(&["set", "k8s", key, "Always"]).says(
        0,
        &[
            "note: k8s/one.yml: containers[1] does not have this value and stays as it is, --create adds it\n",
            "1 value in 1 file changed, 4 are so already\n",
        ],
    );
}

#[test]
fn a_star_means_all_documents() {
    let two = SHOP.replace("Service", "Deployment");
    for (arguments, count, after) in [
        (vec!["set", "[**].name", "x"], 5, two.replace("name: wait", "name: x")),
        (vec!["delete", "metadata[*]"], 2, two.replace("\n  name: web", " {}")),
        (
            vec!["set", "metadata[*]", "x", "--all-documents"],
            2,
            two.replace("  name: web", "  name: x"),
        ),
    ] {
        let after = if arguments[1] == "[**].name" {
            after.replace("name: web", "name: x").replace("name: log", "name: x")
        } else {
            after
        };
        for file in ["k8s/shop.yml", "k8s"] {
            let place = Workplace::new(&[("k8s/shop.yml", &two)]);
            let ran = place.run(&[&arguments[..1], &[file], &arguments[1..]].concat());
            ran.says(0, &[]);
            let changed = ran.messages.lines().filter(|line| line.starts_with("k8s/shop.yml:"));
            assert_eq!(changed.count(), count, "{}", ran.messages);
            assert_eq!(place.read("k8s/shop.yml"), after, "{arguments:?}");
        }
    }
    // without a star, somebody has to say that all of them are meant
    let place = Workplace::new(&[("k8s/shop.yml", &two)]);
    place
        .run(&["set", "k8s", "metadata.name", "x"])
        .says(2, &["k8s/shop.yml: 2 documents have metadata.name", "--all-documents"]);
}

#[test]
fn a_file_with_several_documents_is_answered_like_a_folder() {
    let app = |name: &str, spec: &str| format!("kind: Deployment\nmetadata:\n  name: {name}\nspec:{spec}\n");
    let text = ["a", "b", "c", "d", "e", "f", "g"]
        .map(|name| app(name, " {}"))
        .join("---\n");
    let text = format!("{}---\n{text}---\nkind: Service\n", app("web", "\n  replicas: 1"));
    let place = Workplace::new(&[("k/all.yml", &text)]);
    let set = ["spec.replicas", "2", "--where", "kind=Deployment"];
    for word in ["k/all.yml", "k"] {
        place.write("k/all.yml", &text);
        let ran = place.run(&[&["set", word], &set[..]].concat());
        let notes: &[&str] = if word == "k" {
            &[
                "note: k/all.yml:7 does not have this value and stays as it is, --create adds it\n",
                "note: k/all.yml:27 does not have this value",
                "note: 2 more do not have it\n",
            ]
        } else {
            &["note: k/all.yml: 7 documents with kind=Deployment have no spec.replicas and stay as they are\n"]
        };
        ran.expect(0, "", &[notes, &["k/all.yml:5  spec.replicas  changed\n"]].concat());
        assert!(!ran.messages.contains("Service"), "{}", ran.messages);
        let ran = place.run(&[&["set", word], &set[..], &["--create"]].concat());
        ran.says(
            0,
            &[
                "k/all.yml:11  spec.replicas  new\n",
                "k/all.yml:47  spec.replicas  new\n",
            ],
        );
        assert!(!ran.messages.contains("is a new key"), "{}", ran.messages);
        let ran = place.run(&["delete", word, "spec.replicas", "--all-documents"]);
        ran.says(0, &["k/all.yml:5   spec.replicas  removed\n"]);
        assert_eq!(ran.messages.matches("  removed\n").count(), 8, "{}", ran.messages);
    }
}

#[test]
fn a_change_that_without_leaves_out_says_so() {
    let place = place();
    let before = place.all();
    for (arguments, note) in [
        (
            vec!["set", "compose.yml", "services[*]", "x", "--without", "services"],
            "note: compose.yml: all 3 entries are left out by --without\n",
        ),
        (
            vec!["delete", "compose.yml", EVERY, "--without", EVERY],
            "note: compose.yml: 2 entries are left out by --without\n",
        ),
        (
            vec!["set", "compose.yml", "version", "3", "--without", "services"],
            "note: compose.yml: 1 document is left out by --without\n",
        ),
        (
            vec!["delete", "k8s", "metadata[*]", "--without", "metadata.name"],
            "note: k8s: all 3 entries are left out by --without\n",
        ),
    ] {
        place.run(&arguments).expect(0, "", &[note]);
    }
    assert_eq!(place.all(), before);
    let ran = place.run(&["delete", "compose.yml", EVERY, "--without", "services[*].restart=no"]);
    assert!(!ran.messages.contains("left out"), "{}", ran.messages);
}

#[test]
fn a_typed_line_break_gets_a_note() {
    let place = Workplace::new(&[(
        "a.yml",
        "a: {run: \"x\\ny\"}\nb:\n  run: |\n    x\n    y\nc: {run: z}\n",
    )]);
    let note = "note: a.yml: \\n stays two characters here, and in bash and zsh $'...' makes line breaks of it\n";
    for (path, value, flags, has_note) in [
        ("b.run", r"npm ci\nnpm test", vec![], true),
        ("[*].run", r"npm ci\nnpm test", vec!["--text"], true),
        ("c.run", r"npm ci\nnpm test", vec![], false),
        ("b.run", "npm ci\nprintf '\\n'", vec![], false),
        ("b.run", "\"npm ci\\nnpm test\"", vec!["--yaml"], false),
    ] {
        let arguments = [&["set", "a.yml", path, value, "--dry-run"], &flags[..]].concat();
        let ran = place.run(&arguments);
        ran.says(0, &[]);
        assert_eq!(
            ran.messages.matches(note).count(),
            usize::from(has_note),
            "{path} {}",
            ran.messages
        );
    }
}

#[test]
fn only_a_call_that_works_is_a_tip() {
    let place = Workplace::new(&[
        (
            "a.yml",
            "services:\n  web:\n    environment: {A: 1}\n  api:\n    environment: [A=1]\n",
        ),
        ("b.yml", "services:\n  web: {build: {context: a}}\n  db: {build: .}\n"),
        (
            "k/crd.yml",
            "kind: Definition\nspec:\n  containers:\n    items: {imagePullPolicy: {type: string}}\n",
        ),
        (
            "k/web.yml",
            "kind: Deployment\nspec:\n  containers:\n    - {name: a, imagePullPolicy: Never}\n",
        ),
    ]);
    let before = place.all();
    let policy = ["set", "k", "[**].containers[*].imagePullPolicy", "Always"];
    for (arguments, message) in [
        (
            vec!["set", "a.yml", "services[*].environment[+]", "TZ=UTC"],
            "a.yml: there is nothing at services.web.environment[+]: this is a map, not a list",
        ),
        (
            vec!["set", "a.yml", "services[*].environment[+]", "TZ=UTC", "--create"],
            "a.yml: there is nothing at services.web.environment[+]: this is a map, not a list",
        ),
        (
            [&policy[..], &["--create"]].concat(),
            "k/crd.yml: spec.containers.items.imagePullPolicy is a map with 1 key, and Always would replace all of it",
        ),
    ] {
        let ran = place.run(&arguments);
        ran.expect(2, "", &[message]);
        assert!(
            !ran.messages.contains("[**].environment") && !ran.messages.contains("containers[**]"),
            "{}",
            ran.messages
        );
        assert!(!ran.messages.contains("--yaml"), "{}", ran.messages);
        ran.says(2, &["tip: leave it out with --where or --without"]);
    }
    let context = ["set", "b.yml", "services[*].build.context", "b", "--create"];
    place.run(&context).says(
        2,
        &["tip: ymlio set b.yml 'services[**].build.context' b changes only the ones that are there, however deep\n"],
    );
    assert_eq!(place.all(), before);
    place
        .run(&["set", "b.yml", "services[**].build.context", "b"])
        .says(0, &["changed b.yml"]);
    place
        .run(&[&policy[..], &["--where", "kind=Deployment"]].concat())
        .says(0, &["1 value in 1 file changed"]);
}

#[test]
fn a_new_entry_in_a_new_item_has_the_line_that_it_had_before() {
    for text in ["kind: A\n", "kind: A\nspec:\n  users:\n    - {name: a}\n"] {
        let place = Workplace::new(&[("d/x.yml", text)]);
        let set = ["set", "d", "spec.users[+].name", "x", "--where", "kind=A", "--create"];
        place
            .run(&[&set[..], &["-n"]].concat())
            .expect(0, "d/x.yml:1  spec.users[+].name  new:\n", &[]);
        place.run(&set).says(0, &["d/x.yml:1  spec.users[+].name  new\n"]);
    }
}

#[test]
fn a_new_item_needs_only_its_list() {
    let place = Workplace::new(&[
        ("a/1.yml", "web:\n  ports:\n    - 1\ndb: {image: x}\n"),
        ("a/2.yml", "web:\n  ports: [2, 3]\n"),
    ]);
    place.run(&["set", "a", "[*].ports[+]", "9"]).expect(
        0,
        "",
        &[
            "note: a/1.yml: db does not have this value and stays as it is, --create adds it\n",
            "a/1.yml:4  web.ports[1]  new\na/2.yml:2  web.ports[2]  new\n2 values in 2 files changed\n",
        ],
    );
    place
        .run(&["set", "a/1.yml", "[**].ports[+]", "10"])
        .expect(0, "", &["a/1.yml:5  web.ports[2]  new\n"]);
    assert_eq!(
        place.read("a/1.yml"),
        "web:\n  ports:\n    - 1\n    - 9\n    - 10\ndb: {image: x}\n"
    );
    place
        .run(&["set", "a/1.yml", "[*].ports[+]", "9"])
        .says(2, &["a/1.yml: there is nothing at db.ports: the keys are image"]);
}

#[test]
fn a_change_that_finds_nothing_is_an_error() {
    let place = place();
    let before = place.all();
    for (arguments, message, tip) in [
        (
            vec![
                "set",
                "compose.yml",
                "services[*].restrat",
                "always",
                "--without",
                "services[*].restrat",
            ],
            "compose.yml: nothing here has services[*].restrat, but there is services[*].restart",
            "did you mean ymlio set compose.yml 'services[*].restart' always --without 'services[*].restart'\n",
        ),
        (
            vec!["set", "compose.yml", EVERY, "x", "--without", "services[*].imgae"],
            "compose.yml: nothing here has services[*].imgae, but there is services[*].image",
            "did you mean ymlio set compose.yml 'services[*].restart' x --without 'services[*].image'\n",
        ),
        (
            vec!["set", "compose.yml", EVERY, "x", "--where", "image=postgres:17"],
            "compose.yml: nothing here has image, but there is services[*].image",
            "--where 'services[*].image=postgres:17'\n",
        ),
        (
            vec!["delete", "k8s", "[**].imgae"],
            "k8s: nothing here has [**].imgae, but there is [**].image",
            "did you mean ymlio delete k8s '[**].image'\n",
        ),
        (
            vec![
                "set",
                "compose.yml",
                "services[*].image",
                "nginx:1.29",
                "--where",
                "services[*].image=nginx:1.72",
            ],
            "compose.yml: none of the 3 entries at services[*] has services[*].image=nginx:1.72",
            "tip: ymlio get compose.yml 'services[*].image' shows the values\n",
        ),
        (
            vec!["set", "k8s", "[**].image", "x", "--where", "[**].image=nginx:9"],
            "none of the 5 entries at [**].image has [**].image=nginx:9",
            "",
        ),
        (
            vec!["set", "k8s", "[**].image", "x", "--where", "kind=Pod"],
            "none of the 2 files has a document with kind=Pod",
            "",
        ),
        (
            vec!["set", "k8s", "spec[*].image", "x", "--where", "kind=Service"],
            "no document with kind=Service has spec[*].image",
            "",
        ),
        (
            vec!["set", "compose.yml", EVERY, "x", "--where", "version=3"],
            "compose.yml: no document has version=3",
            "",
        ),
        (
            vec!["set", "compose.yml", "[**].privileged", "true"],
            "compose.yml: nothing here has [**].privileged",
            "",
        ),
        (
            vec!["set", "empty.yml", EVERY, "x"],
            "empty.yml: services has no entries",
            "",
        ),
        (
            vec!["set", "compose.yml", "service[*].restart", "x"],
            "compose.yml: there is nothing at service: the keys are services",
            "did you mean ymlio set compose.yml 'services[*].restart' x\n",
        ),
        (
            vec!["set", "k8s", "service[*].restart", "x"],
            "none of the 2 files has service",
            "",
        ),
        (
            vec![
                "set",
                "k8s",
                "metadata.name",
                "x",
                "spec[*].nothing",
                "y",
                "--all-documents",
            ],
            "none of the 3 entries at spec[*] has spec[*].nothing",
            "--create adds it\n",
        ),
        (
            vec![
                "set",
                "k8s/shop.yml",
                "spec.replicas",
                "3",
                "--without",
                "kind=Deployment",
            ],
            "k8s/shop.yml: none of the documents without kind=Deployment has spec.replicas",
            "--create adds it\n",
        ),
        (
            vec!["set", "compose.yml:4", "x", "--where", "version=3"],
            "compose.yml:4 is in a document without version=3",
            "",
        ),
    ] {
        place
            .run(&arguments)
            .expect(2, "", &[&format!("error: {message}\n"), tip]);
    }
    assert_eq!(place.all(), before);
}

#[test]
fn a_without_that_leaves_out_nothing_changes_nothing() {
    let place = place();
    let before = place.all();
    let star = "but there is services[*].";
    let nothing = "so --without leaves out nothing\n";
    for (without, message, right) in [
        ("services.restart", star, "services[*].restart"),
        ("services.image=postgres:17", star, "services[*].image=postgres:17"),
        ("services[*].images", star, "services[*].image"),
        ("services[*].image=postgres", nothing, ""),
        ("services[*].image=Postgres:17", nothing, ""),
    ] {
        for arguments in [
            vec!["delete", "compose.yml", "services[*]"],
            vec!["set", "compose.yml", EVERY, "always"],
            vec!["set", "compose.yml", "services.db.image", "x"],
            vec!["delete", "compose.yml:3"],
            vec!["delete", ".", "services[*]"],
        ] {
            let ran = place.run(&[&arguments[..], &["--without", without]].concat());
            ran.expect(2, "", &["nothing here has ", message]);
            if right.is_empty() {
                let file = arguments[1].trim_end_matches(":3");
                let tip = format!("tip: ymlio get {file} 'services[*].image' shows the values\n");
                ran.says(2, &[&tip]);
                assert!(!ran.messages.contains("postgres:17"), "{}", ran.messages);
            } else {
                ran.says(2, &["did you mean ymlio ", &format!("--without '{right}'\n")]);
            }
        }
    }
    let change = ["set", "k8s", "[**].image", "x", "--without"];
    for (without, message) in [
        (
            "kind=Pod",
            "error: k8s: nothing here has kind=Pod, so --without leaves out nothing\n\n  \
             tip: take this --without away if that is right\n",
        ),
        (
            "[**].containers.name=log",
            "error: k8s: nothing here has [**].containers.name, but there is [**].containers[*].name\n",
        ),
    ] {
        let without = if without.starts_with('[') {
            vec!["set", "k8s", "[**].containers", "[]", "--yaml", "--without", without]
        } else {
            [&change[..], &[without]].concat()
        };
        place.run(&without).expect(2, "", &[message]);
    }
    // a question shows what it found, so a note is enough
    let ask = ["get", "--path", "compose.yml", "services[*]", "--without"];
    place.run(&[&ask[..], &["services[*].image=postgres"]].concat()).expect(
        0,
        "services.web\nservices.worker\nservices.db\n",
        &[
            "note: compose.yml: nothing here has services[*].image=postgres, so --without leaves out nothing, \
           ymlio get compose.yml 'services[*].image' shows the values\n",
        ],
    );
    assert_eq!(place.all(), before);
}

#[test]
fn a_value_with_brackets_belongs_to_its_condition() {
    let text =
        "rules:\n  - {path: \"spec.rules[0].name\", on: 1}\n  - {path: b, on: 1}\n  - {path: \"[a=b]\", on: 1}\n";
    let place = Workplace::new(&[("a.yml", text)]);
    for (flag, value, left) in [
        ("--without", "spec.rules[0].name", vec![0]),
        ("--without", "[a=b]", vec![2]),
        ("--where", "spec.rules[0].name", vec![1, 2]),
    ] {
        place.write("a.yml", text);
        let condition = format!("rules[*].path={value}");
        place
            .run(&["set", "a.yml", "rules[*].on", "2", flag, &condition])
            .says(0, &["changed a.yml"]);
        let after = place.read("a.yml");
        let same: Vec<usize> = (0..3)
            .filter(|number| text.lines().nth(number + 1) == after.lines().nth(number + 1))
            .collect();
        assert_eq!(same, left, "{flag} {condition}");
    }
}

#[test]
fn what_is_gone_can_be_deleted_again() {
    let place = place();
    place.write("chart.yml", "apiVersion: v2\nappVersion: \"1\"\n");
    for (arguments, again) in [
        (
            vec!["delete", "compose.yml", EVERY],
            "note: compose.yml: none of the 3 entries at services[*] has services[*].restart\n",
        ),
        (
            vec![
                "delete",
                "compose.yml",
                "services[*]",
                "--where",
                "services[*].image=nginx:1.27",
            ],
            "note: compose.yml: none of the 2 entries at services[*] has services[*].image=nginx:1.27\n",
        ),
        (
            vec!["delete", "compose.yml", "services[*]"],
            "note: compose.yml: services has no entries\n",
        ),
        (
            vec!["delete", "k8s", "[**].containers[*].name"],
            "note: none of the 4 entries at [**].containers[*] has [**].containers[*].name\n",
        ),
        (
            vec!["delete", "k8s", "[**].image"],
            "note: none of the 2 files has [**].image\n",
        ),
        (
            vec!["delete", "chart.yml", "[**].appVersion"],
            "note: chart.yml: nothing here has [**].appVersion, close to it is [**].apiVersion\n",
        ),
        (
            vec!["delete", "k8s", "[*]", "--where", "kind=Service"],
            "note: none of the 2 files has a document with kind=Service\n",
        ),
    ] {
        let before = place.all();
        place.run(&arguments).says(0, &["  removed\n"]);
        let after = place.all();
        assert_ne!(after, before);
        let ran = place.run(&arguments);
        ran.expect(0, "", &[again]);
        assert!(!ran.messages.contains("did you mean"), "{}", ran.messages);
        assert_eq!(place.all(), after);
    }
    // a mistake is still an error, and then nothing is said about the other path
    let place = self::place();
    for (path, message) in [
        (
            "services[*].imgae",
            "error: compose.yml: nothing here has services[*].imgae, but there is",
        ),
        (
            "service[*].image",
            "error: compose.yml: there is nothing at service: the keys are services\n",
        ),
        ("services.gone", "error: compose.yml: there is nothing at services.gone"),
    ] {
        let ran = place.run(&["delete", "compose.yml", "services[*].privileged", path]);
        ran.expect(2, "", &[message]);
        assert!(!ran.messages.contains("privileged has"), "{}", ran.messages);
    }
}

#[test]
fn a_key_that_nobody_has_can_stand_behind_without() {
    let place = place();
    let note = "nothing here has ";
    let same = [
        "set",
        "compose.yml",
        "services[*].init",
        "true",
        "--without",
        "services[*].init",
    ];
    let ran = place.run(&same);
    ran.says(0, &["changed compose.yml (3 lines added"]);
    assert!(!ran.messages.contains(note), "{}", ran.messages);
    let set = [
        "set",
        "compose.yml",
        "services[*].init",
        "1",
        "--without",
        "services[*].keep",
    ];
    place.run(&set).says(
        0,
        &["note: compose.yml: nothing here has services[*].keep, so --without leaves out nothing\n"],
    );
    place
        .run(&["set", "k8s", "[**].image", "x", "--without", "metadata.labels"])
        .says(
            0,
            &["note: k8s: nothing here has metadata.labels, so --without leaves out nothing\n"],
        );
    // it is there, but not next to an image
    place
        .run(&["set", "k8s", "[**].image", "y", "--without", "[**].metadata"])
        .says(
            0,
            &[
                "note: k8s: no entry here has [**].metadata, so --without leaves out nothing\n",
                "5 values in 2 files changed",
            ],
        );
}

#[test]
fn delete_stops_if_the_key_behind_without_is_nowhere() {
    let place = place();
    let before = place.all();
    for (file, path, key, has) in [
        ("compose.yml", "services[*].image", "services[*].keep", "nothing here"),
        ("compose.yml", "services[*].image", "keep", "nothing here"),
        ("compose.yml", "services.db", "keep", "nothing here"),
        ("compose.yml:3", "", "keep", "nothing here"),
        (".", "[**].image", "[**].keep", "nothing here"),
        ("k8s", "[**].image", "[**].metadata", "no entry here"),
    ] {
        let mut arguments = vec!["delete", file, path, "--without", key];
        arguments.retain(|word| !word.is_empty());
        let name = file.split(':').next().unwrap();
        let message = format!(
            "error: {name}: {has} has {key}, so --without leaves out nothing\n\n  \
             tip: take this --without away if that is right\n"
        );
        place.run(&arguments).expect(2, "", &[&message]);
    }
    // nothing would go, so a script can run it again
    let gone = [
        "delete",
        "compose.yml",
        "services[*].gone",
        "--without",
        "services[*].keep",
    ];
    place.run(&gone).says(0, &["compose.yml stays as it is"]);
    assert_eq!(place.all(), before);
}

#[test]
fn a_condition_that_is_deeper_than_its_star_says_is_named() {
    let pod = "kind: Pod\nspec:\n  securityContext: {runAsUser: 1}\n  containers:\n    - name: good\n      image: a\n      \
               resources: {limits: {memory: 1Gi}}\n      ports:\n        - {name: web}\n    - name: bad\n      image: b\n";
    let place = Workplace::new(&[("k/pod.yml", pod), ("k/other.yml", "kind: Service\n")]);
    let before = place.all();
    for (path, condition, right) in [
        (
            "[**].containers[*].name",
            "[**].limits.memory",
            "[**].containers[*].resources.limits.memory",
        ),
        (
            "[**].containers[*].name",
            "[**].limits.memory=1Gi",
            "[**].containers[*].resources.limits.memory=1Gi",
        ),
        ("[**].image", "[**].limits", "[**].resources.limits"),
        (
            "[**].containers[*].image",
            "[**].name=web",
            "[**].containers[*].ports[*].name=web",
        ),
        (
            "[**].containers[*].name",
            "[**].runAsUser",
            "[**].securityContext.runAsUser",
        ),
    ] {
        for file in ["k/pod.yml", "k"] {
            for flag in ["--where", "--without"] {
                let works = place.run(&["get", file, path, flag, right]);
                assert_eq!(works.code, 0, "{}", works.messages);
                for start in [vec!["get"], vec!["paths"], vec!["delete"], vec!["set"]] {
                    let value = if start == ["set"] { vec!["x"] } else { vec![] };
                    let ran = place.run(&[&start[..], &[file, path], &value, &[flag, condition]].concat());
                    let there = format!("but there is {right}\n");
                    let is_question = start == ["get"] || start == ["paths"];
                    if is_question || (start == ["delete"] && flag == "--where") {
                        // nothing goes, and a script can run it again
                        ran.says(0, &["note: ", &there]);
                        assert_eq!(ran.output.is_empty(), !is_question || flag == "--where");
                    } else {
                        let first = match (flag, path, start[0]) {
                            ("--where", ..) => "  tip: did you mean ",
                            (_, "[**].image", "set") => {
                                "'spec.containers[*].image' x --without 'spec.containers[*].limits'\n"
                            }
                            _ => "  tip: take this --without away if that is right\n  tip: did you mean ",
                        };
                        ran.expect(2, "", &[&there, first, &format!("{flag} '{right}'\n")]);
                    }
                }
            }
        }
    }
    assert_eq!(place.all(), before);
    // the key is next to one of them, so the others are really without it
    let ran = place.run(&["get", "k/pod.yml", "[**].image", "--without", "[**].resources"]);
    ran.expect(0, "b\n", &[]);
    // what is typed stays, and a key above the entries is no tip
    for (path, condition, message) in [
        (
            "[**].containers",
            "[**].ports[0]",
            "error: k/pod.yml: no entry here has [**].ports[0], but there is [**].containers[*].ports[0]\n",
        ),
        (
            "[**].limits.memory",
            "[**].resources",
            "note: k/pod.yml: no entry here has [**].resources, so --without leaves out nothing\n",
        ),
    ] {
        let ran = place.run(&[
            "set",
            "k/pod.yml",
            path,
            "x",
            "--yaml",
            "--without",
            condition,
            "--dry-run",
        ]);
        assert!(ran.messages.starts_with(message), "{}", ran.messages);
    }
    // or it has another value there, so only the value is wrong
    let ask = ["get", "k/pod.yml", "[**].image", "--where", "[**].name=web"];
    place
        .run(&ask)
        .expect(0, "", &["note: k/pod.yml: nothing found, 2 entries looked at\n"]);
    let set = ["set", "k/pod.yml", "[**].image", "x", "--without", "[**].name=web"];
    place.run(&set).expect(
        2,
        "",
        &["error: k/pod.yml: no entry here has [**].name=web, so --without leaves out nothing\n"],
    );
}

#[test]
fn a_tip_offers_a_value_that_was_probably_meant() {
    let text = "a: {name: \"postgres:14\"}\nb: {name: \"postgres:16-alpine\"}\nc: {name: \"redis:7\"}\n";
    let place = Workplace::new(&[("a.yml", text)]);
    for (typed, right) in [
        ("postgres:16", Some("postgres:16-alpine")),
        ("redis", Some("redis:7")),
        ("postgers:14", Some("postgres:14")),
        ("Redis:7", Some("redis:7")),
        // another version, or two that fit
        ("postgres:15", None),
        ("postgres", None),
        ("redis:77", None),
    ] {
        for flag in ["--where", "--without"] {
            let condition = format!("[*].name={typed}");
            let ran = place.run(&["set", "a.yml", "[*].name", "x", flag, &condition]);
            assert_eq!(ran.code, 2, "{}", ran.messages);
            match right {
                Some(right) => {
                    let tip = format!("did you mean ymlio set a.yml '[*].name' x {flag} '[*].name={right}'\n");
                    assert!(ran.messages.contains(&tip), "{typed}: {}", ran.messages);
                }
                None => assert!(!ran.messages.contains("did you mean"), "{typed}: {}", ran.messages),
            }
        }
    }
    assert_eq!(place.read("a.yml"), text);
}

#[test]
fn no_message_about_a_condition_or_an_item_shows_a_password() {
    let secret = "kind: Secret\ndata: {password: hunter2}\nusers:\n  - {name: ada, password: hunter3}\n";
    let several = format!("{secret}---\n{secret}");
    let place = Workplace::new(&[("one.yml", secret), ("two.yml", &several), ("k/a.yml", &several)]);
    let every = "users[*].password";
    for (file, typed, words) in [
        ("one.yml", "data.password", "one.yml data.password"),
        (
            "two.yml",
            "data.password",
            "two.yml data.password --where data.password",
        ),
        ("k", "data.password", "k data.password"),
        ("k/*.yml", "data.password", "'k/*.yml' data.password"),
        ("two.yml", every, "two.yml 'users[*].password'"),
        ("k", every, "k 'users[*].password'"),
    ] {
        let condition = format!("{typed}=hunter");
        let path = if typed == every { "users[*].name" } else { "kind" };
        let command = format!("ymlio get {words} shows the values\n");
        for call in [
            vec!["get", file, path, "--where", &condition],
            vec!["paths", file, path, "--where", &condition],
            vec!["get", file, path, "--without", &condition],
            vec!["set", file, path, "x", "--where", &condition],
            vec!["set", file, path, "x", "--without", &condition],
            vec!["delete", file, path, "--where", &condition],
        ] {
            let ran = place.run(&call);
            // an entry that is not there can be deleted twice, so that is only a note
            let has_command = call[0] != "delete" || typed != every;
            assert_eq!(
                ran.messages.contains(&command),
                has_command,
                "{call:?}: {}",
                ran.messages
            );
            assert!(
                !ran.messages.contains("hunter2") && !ran.messages.contains("hunter3"),
                "{call:?}: {}",
                ran.messages
            );
        }
        // the command works
        let words: Vec<_> = words.split(' ').map(|word| word.trim_matches('\'')).collect();
        let shown = place.run(&[&["get"], &words[..]].concat());
        assert!(
            shown.code == 0 && shown.output.starts_with("hunter"),
            "{}",
            shown.messages
        );
    }
    let ran = place.run_with(secret, &["get", "-", "kind", "--where", "data.password=h"]);
    ran.expect(0, "", &["note: standard input: nothing found, 1 document looked at\n"]);
    for (path, message) in [
        ("users[password=h].name", "no item of the list has this password"),
        ("users[name=x].password", "the items have the name \"ada\""),
    ] {
        for call in [vec!["get", "one.yml", path], vec!["set", "one.yml", path, "x"]] {
            let ran = place.run(&call);
            ran.expect(2, "", &[message]);
            assert!(!ran.messages.contains("hunter"), "{}", ran.messages);
        }
    }
}

#[test]
fn the_list_of_changes_does_not_show_a_password() {
    let secret = "kind: Secret\nstringData:\n  password: hunter2\n  user: ada\n";
    let several = format!("{secret}---\n{secret}");
    let path = "stringData.password";
    for (call, places) in [
        (vec!["one.yml:3"], vec!["one.yml:3"]),
        (vec!["one.yml", "[**].password"], vec!["one.yml:3"]),
        (
            vec!["two.yml", path, "--where", "kind=Secret"],
            vec!["two.yml:3", "two.yml:8"],
        ),
        (vec!["two.yml", path, "--all-documents"], vec!["two.yml:3", "two.yml:8"]),
        (vec!["k", path], vec!["k/a.yml:3", "k/b.yml:3"]),
        (vec!["k", "[*].password"], vec!["k/a.yml:3", "k/b.yml:3"]),
    ] {
        let list = |what: &str| -> String {
            places
                .iter()
                .map(|place| format!("{place}  {path}  {what}\n"))
                .collect()
        };
        // the value follows the place
        let end = if call.len() == 1 { 1 } else { 2 };
        let set = [&["set"], &call[..end], &["swordfish"], &call[end..]].concat();
        let delete = [&["delete"], &call[..]].concat();
        for (arguments, what, with_values) in [
            (set, "changed", "hunter2 -> swordfish"),
            (delete, "removed", "removed: hunter2"),
        ] {
            let files = [
                ("one.yml", secret),
                ("two.yml", &several),
                ("k/a.yml", secret),
                ("k/b.yml", secret),
            ];
            let place = Workplace::new(&files.map(|(name, text)| (name, text)));
            let shown = place.run(&[&arguments[..], &["-n"]].concat());
            if call[0] == "k" {
                assert_eq!(shown.output, list(with_values));
            }
            let ran = place.run(&arguments);
            ran.expect(0, "", &[&list(what)]);
            for value in ["hunter2", "swordfish"] {
                assert!(!ran.messages.contains(value), "{arguments:?}: {}", ran.messages);
            }
        }
    }
}

#[test]
fn the_list_of_changes_has_the_line_of_the_key() {
    let place = place();
    place
        .run(&["delete", "compose.yml", "services[*]", "--where", "services[*].build=."])
        .says(0, &["compose.yml:6  services.worker  removed\n"]);
    let delete = [
        "delete",
        "k8s",
        "[**].containers[*]",
        "--where",
        "[**].containers[*].name=log",
    ];
    let list = "k8s/backup.yml:10:9  spec.jobTemplate.spec.containers[1]  removed: {name: log, image: fluent:1}\n\
                k8s/shop.yml:10:5    spec.containers[1]                   removed: name: log image: fluent:1\n";
    place.run(&[&delete[..], &["-n"]].concat()).expect(0, list, &[]);
    place.run(&delete).says(
        0,
        &[
            "k8s/backup.yml:10:9  spec.jobTemplate.spec.containers[1]  removed\n",
            "k8s/shop.yml:10:5    spec.containers[1]                   removed\n",
        ],
    );
    place
        .run(&["set", "compose.yml", "services[*].deploy", "{replicas: 2}"])
        .says(0, &["compose.yml:5   services.web.deploy  new\n"]);
}

#[test]
fn a_change_with_two_meanings_is_refused() {
    let place = place();
    place.write("nest.yml", "labels:\n  labels: x\n  a: 1\n");
    place.write(
        "chart.yml",
        "services:\n  a: {{ .Values.a }}\n{{- if .Values.b }}\n  b: 1\n{{- end }}\n",
    );
    let before = place.all();
    for (arguments, message, tip) in [
        (
            vec![
                "set",
                "compose.yml",
                "version",
                "4",
                EVERY,
                "always",
                "--without",
                EVERY,
            ],
            "--without services[*].restart fits the path services[*].restart, but not version",
            "change version in a call of its own\n",
        ),
        (
            vec![
                "set",
                "compose.yml",
                "services[*].image",
                "x",
                "--where",
                "[**].image=nginx:1.27",
            ],
            "--where [**].image=nginx:1.27 and the path services[*].image do not start with the same [*]",
            "such as --where 'services[*].image=nginx:1.27'\n",
        ),
        (
            vec!["set", "compose.yml", "[**]", "x"],
            "the path [**] needs a key behind [**]",
            "",
        ),
        (
            vec!["delete", "compose.yml", "[**]"],
            "the path [**] needs a key behind [**]",
            "",
        ),
        (
            vec!["set", "nest.yml", "[**].labels", "{}", "--yaml"],
            "nest.yml: labels.labels is inside of labels, so both cannot be set",
            "name one of them\n",
        ),
        (
            vec!["set", "chart.yml", "services[*]", "x"],
            "chart.yml: services[*] needs all entries, and only the running template knows them",
            "",
        ),
        (
            vec!["set", "compose.yml", "services[*]", "x"],
            "compose.yml: services.web is a map with 2 keys, and x would replace all of it",
            "tip: leave it out with --where or --without\n",
        ),
    ] {
        place
            .run(&arguments)
            .expect(2, "", &[&format!("error: {message}"), tip]);
    }
    assert_eq!(place.all(), before);
    // the outer one takes the inner one with it
    place
        .run(&["delete", "nest.yml", "[**].labels"])
        .expect(0, "", &["nest.yml:1  labels  removed\n"]);
    assert_eq!(place.read("nest.yml"), "{}\n");
}

#[test]
fn one_entry_that_cannot_change_stops_everything() {
    let place = place();
    place.write("a/first.yml", "services:\n  web: {build: {context: a}}\n");
    place.write(
        "a/second.yml",
        "services:\n  web: {build: {context: a}}\n  db: {build: .}\n",
    );
    place.write(
        "a/shared.yml",
        "base: &base {x: 1}\nservices:\n  web: {x: 1}\n  db: *base\n",
    );
    let before = place.all();
    let context = "services[*].build.context";
    for (arguments, message, tip) in [
        (
            vec!["set", "a/second.yml", context, "b"],
            "a/second.yml: there is nothing at services.db.build.context: this is a single value, not a map",
            "ymlio set a/second.yml 'services[**].build.context' b changes only the ones that are there, however deep\n",
        ),
        (
            vec!["set", "a/f*.yml", "services[*].build.context.x", "b", "--create"],
            "a/first.yml: there is nothing at services.web.build.context.x: this is a single value, not a map",
            "",
        ),
        (
            vec!["set", "a/*d.yml", context, "b", "--create"],
            "a/second.yml: there is nothing at services.db.build.context: this is a single value, not a map",
            "",
        ),
        (
            vec!["set", "a/shared.yml", "services[*].x", "2"],
            "a/shared.yml: services.db.x comes from the alias on line 4, change it at the anchor &base on line 1",
            "",
        ),
        (
            vec!["set", "compose.yml", "services[*].deploy.replicas", "2"],
            "compose.yml: there is nothing at services.web.deploy: the keys are image, restart. \
             The rest of the path is missing too, --create adds all of it",
            "",
        ),
        (
            vec!["set", "compose.yml", EVERY, "[1"],
            "compose.yml: the new value: this is not valid YAML",
            "",
        ),
    ] {
        place.run(&arguments).says(2, &[&format!("error: {message}"), tip]);
    }
    assert_eq!(place.all(), before);
    place
        .run(&["set", "a", "[**].build.context", "b"])
        .says(0, &["2 values in 2 files changed"]);
}

#[test]
fn shared_values_change_once_and_a_second_run_changes_nothing() {
    let shared = "services:\n  a: &a {x: 1, y: &y 5}\n  b: *a\n  c: {<<: *a, z: 1}\n  d: {y: *y}\n";
    let place = Workplace::new(&[("shared.yml", shared)]);
    for (path, value, expected) in [
        (
            "services[*].x",
            "2",
            shared.replace("x: 1", "x: 2").replace("*y}", "*y, x: 2}"),
        ),
        ("services[*].z", "3", String::new()),
    ] {
        place.write("shared.yml", shared);
        let set = ["set", "shared.yml", path, value];
        if expected.is_empty() {
            // `a` and `b` are one map
            place.run(&set).says(0, &["the alias *a gets the new value too"]);
            let all = place.run(&["get", "shared.yml", path]);
            all.expect(0, "3\n3\n3\n3\n", &[]);
        } else {
            place.run(&set).says(0, &["changed shared.yml ("]);
            assert_eq!(place.read("shared.yml"), expected);
        }
        let after = place.read("shared.yml");
        place.run(&set).says(0, &["shared.yml stays as it is"]);
        assert_eq!(place.read("shared.yml"), after);
    }
    let outside = "base: &base {x: 1}\nservices:\n  a: *base\n  b: {x: 2}\n";
    place.write("shared.yml", outside);
    // the shared value is already right
    place
        .run(&["set", "shared.yml", "services[*].x", "1"])
        .says(0, &["services.b.x  changed\n"]);
    assert_eq!(place.read("shared.yml"), outside.replace("x: 2", "x: 1"));
}

#[test]
fn a_shared_map_does_not_hide_an_entry() {
    let place = Workplace::new(&[
        ("a.yml", "image: &n {env: {}, a: {}}\nb: {restart: *n}\n"),
        ("b.yml", "base: &n {image: x}\nweb: {<<: *n, on: 1}\n"),
    ]);
    let before = place.all();
    // b.restart.env is image.env, which gets a key of its own at the same time
    place.run(&["set", "a.yml", "[*][*].env", "x"]).says(
        2,
        &["error: a.yml: b.restart.env comes from the alias on line 2, change it at the anchor &n on line 1\n"],
    );
    place.run(&["set", "b.yml", "base", "x", "--yaml"]).says(
        2,
        &[
            "error: b.yml: ",
            "the merge key << needs a map, and it would have none any more",
        ],
    );
    assert_eq!(place.all(), before);
}

/// The files of ESPHome and Home Assistant have such lines, and 1.0 could work with them.
#[test]
fn a_merge_key_can_have_a_tag_of_another_program() {
    let device = "<<: !include common.yaml\nname: a\n";
    let base = "base: &b\n  x: 1\nweb:\n  <<: *b\n";
    let place = Workplace::new(&[
        ("a.yml", device),
        ("all.yml", "z: 1\n"),
        ("web.yml", base),
        ("circle.yml", "<<: << parameters.x >>\n"),
    ]);
    place
        .run(&["combine", "a.yml", "circle.yml", "--stdout", "--short-keys"])
        .expect(
            0,
            "a:\n  <<: !include common.yaml\n  name: a\ncircle:\n  <<: << parameters.x >>\n",
            &[],
        );
    place
        .run(&["combine", "a.yml", "-o", "all.yml", "--extend"])
        .expect(0, "", &[]);
    assert_eq!(
        place.read("all.yml"),
        "z: 1\na.yml:\n  <<: !include common.yaml\n  name: a\n"
    );
    place.run(&["split", "web.yml", "-o", "parts"]).expect(0, "", &[]);
    place.write("parts/web.yml", "<<: !include web.yaml\n");
    place.run(&["combine", "parts", "--into", "web.yml"]).expect(0, "", &[]);
    assert_eq!(place.read("web.yml"), base.replace("*b", "!include web.yaml"));
    let value = ["set", "all.yml", "new", "{<<: !include x.yaml}", "--yaml"];
    place.run(&value).expect(0, "", &["changed all.yml"]);
    // without a tag, no program could read the file any more
    place.write("web.yml", base);
    for value in ["3", "null"] {
        place.run(&["set", "web.yml", "web.<<", value, "--yaml"]).expect(
            2,
            "",
            &["the merge key << needs a map, and it would have none any more"],
        );
    }
    assert_eq!(place.read("web.yml"), base);
}

#[test]
fn a_merge_key_needs_its_map_only_at_the_end_of_a_call() {
    let text = "base: &base {a: 1}\none:\n  <<: *base\n  b: 2\n";
    let place = Workplace::new(&[
        (
            "patch.json",
            r#"[{"op": "replace", "path": "/base", "value": 1}, {"op": "remove", "path": "/one/<<"}]"#,
        ),
        ("half.json", r#"[{"op": "replace", "path": "/base", "value": 1}]"#),
    ]);
    for (arguments, expected) in [
        (
            vec!["patch", "a.yml", "patch.json"],
            Some("base: &base 1\none:\n  b: 2\n"),
        ),
        (
            vec!["set", "a.yml", "base", "1", "base", "{c: 3}", "--yaml"],
            Some("base: &base {c: 3}\none:\n  <<: *base\n  b: 2\n"),
        ),
        (
            vec!["set", "a.yml", "base", "1", "one.<<", "{x: 1}", "--yaml"],
            Some("base: &base 1\none:\n  <<: {x: 1}\n  b: 2\n"),
        ),
        (vec!["patch", "a.yml", "half.json"], None),
        (vec!["set", "a.yml", "base", "1", "one.b", "3", "--yaml"], None),
        (vec!["set", ".", "base", "1", "--yaml"], None),
    ] {
        place.write("a.yml", text);
        let ran = place.run(&arguments);
        assert_eq!(
            place.read("a.yml"),
            expected.unwrap_or(text),
            "{arguments:?}: {}",
            ran.messages
        );
        let message = "the merge key << needs a map, and it would have none any more";
        assert_eq!(
            (ran.code == 0, ran.messages.contains(message)),
            (expected.is_some(), expected.is_none())
        );
    }
}

/// The value in the base could be a password, so no note shows it.
#[test]
fn delete_says_if_a_merge_key_still_brings_the_key() {
    const FILE: &str = "base: &base {key: hunter2, other: hunter2}\ns:\n  a:\n    <<: *base\n    key: 1\n    other: 1\n  b:\n    \
                        key: 2\n    <<: *base\n  c:\n    key: 3\n  d:\n    <<: {key: hunter2}\n    key: 4\n  e:\n    \
                        <<: [*base]\n    key: 5\n    list: [1, 2]\n";
    let place = Workplace::new(&[("k/a.yml", FILE), ("k/b.yml", "s: {b: {key: 1}}\n")]);
    let from_base = |path: &str| format!("{path} is still there, because << takes it from &base\n");
    for (paths, expected) in [
        (vec!["k/a.yml", "s.a.key"], from_base("s.a.key")),
        (vec!["k/a.yml", "/s/a/key"], from_base("/s/a/key")),
        (vec!["k/a.yml:5"], from_base("s.a.key")),
        (vec!["k/a.yml", "s.a.key", "-n"], from_base("s.a.key")),
        (vec!["k/a.yml", "s.b.key", "s.c.key"], from_base("s.b.key")),
        (vec!["k", "s.b.key"], from_base("s.b.key")),
        (
            vec!["k/a.yml", "s.d.key"],
            "s.d.key is still there, because << brings it\n".into(),
        ),
        (
            vec!["k/a.yml", "s.e.key"],
            "s.e.key is still there, because << brings it\n".into(),
        ),
        (
            vec!["k/a.yml", "s.b.key", "s.a.key"],
            "s.a.key, s.b.key are still there, because << brings them\n".into(),
        ),
        (
            vec!["k/a.yml", "s[*].key"],
            "s.a.key, s.b.key, s.d.key, s.e.key are still there, because << brings them\n".into(),
        ),
        (
            vec!["k/a.yml", "s[*].key", "s.a.other"],
            "s.a.key, s.a.other, s.b.key and 2 more are still there, because << brings them\n".into(),
        ),
        // the base or the merge key goes too
        (vec!["k/a.yml", "s.a.key", "base.key"], String::new()),
        (vec!["k/a.yml", "s.a.key", "s.a.<<"], String::new()),
        (vec!["k/a.yml", "s.a.key", "s.a"], String::new()),
        // the numbers of the other items change
        (vec!["k/a.yml", "s.a.key", "s.e.list[0]"], String::new()),
        (vec!["k/a.yml", "s.c.key"], String::new()),
        (vec!["k/a.yml", "s.e.list"], String::new()),
    ] {
        place.write("k/a.yml", FILE);
        place.write("k/b.yml", "s: {b: {key: 1}}\n");
        let ran = place.run(&[&["delete"], &paths[..]].concat());
        ran.says(0, &[&expected]);
        assert_eq!(
            ran.messages.contains("still there"),
            !expected.is_empty(),
            "{}",
            ran.messages
        );
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
        assert_eq!(place.read("k/a.yml") == FILE, paths.contains(&"-n"), "{paths:?}");
    }
    let expected = FILE.replace("    key: 1\n", "");
    place
        .run_with(FILE, &["delete", "-", "s.a.key"])
        .expect(0, &expected, &[&from_base("s.a.key")]);
}

#[test]
fn patch_says_if_a_merge_key_still_brings_a_removed_key() {
    let text = "base: &base {key: hunter2, other: hunter2}\na:\n  <<: *base\n  key: 1\n  other: 1\nl:\n  - {<<: *base, key: 1}\nb: 1\nm: [1]\n";
    let place = Workplace::new(&[("a.yml", text)]);
    let remove = |path: &str| format!("{{op: remove, path: {path}}}");
    let key = remove("/a/key");
    let from_base = |path: &str| format!("note: a.yml: {path} is still there, because << takes it from &base\n");
    for (operations, expected) in [
        (key.clone(), from_base("/a/key")),
        ("{op: move, from: /a/key, path: /b}".into(), from_base("/a/key")),
        (remove("/l/0/key"), from_base("/l/0/key")),
        (
            [key.clone(), remove("/a/other")].join(", "),
            "/a/key, /a/other are still there, because << brings them\n".into(),
        ),
        (
            [key.clone(), "{op: add, path: /a/key, value: 2}".into()].join(", "),
            String::new(),
        ),
        ([key.clone(), remove("/base/key")].join(", "), String::new()),
        ([key.clone(), remove("/a")].join(", "), String::new()),
        // the item with this number is another one then
        (
            [remove("/l/0/key"), "{op: add, path: /l/0, value: 1}".into()].join(", "),
            String::new(),
        ),
        // another list has nothing to do with it
        ([key.clone(), remove("/m/0")].join(", "), from_base("/a/key")),
        (
            [remove("/l/0/key"), "{op: add, path: /m/-, value: 2}".into()].join(", "),
            from_base("/l/0/key"),
        ),
        (remove("/b"), String::new()),
    ] {
        let ran = place.run_with(&format!("[{operations}]"), &["patch", "-n", "a.yml", "-"]);
        ran.says(0, &[&expected]);
        let has_note = ran.messages.contains("still there");
        assert_eq!(has_note, !expected.is_empty(), "{operations}: {}", ran.messages);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
}

#[test]
fn delete_says_in_which_documents_a_merge_key_still_brings_the_key() {
    let text = "a: &a {x: 7}\nweb: {<<: *a, x: 1}\n---\nb: &b {x: 7}\nweb: {<<: *b, x: 3}\n---\nweb: {x: 3}\n";
    let place = Workplace::new(&[("a.yml", text)]);
    for (paths, still) in [
        (
            vec!["web[*]"],
            "note: a.yml: web.x in document 1, web.x in document 2 are still there, because << brings them\n",
        ),
        (
            vec!["web.x", "--document", "2"],
            "note: a.yml: web.x in document 2 is still there, because << takes it from &b\n",
        ),
    ] {
        place
            .run(&[&["delete", "a.yml", "-n"], &paths[..]].concat())
            .says(0, &[still]);
    }
}

#[test]
fn conditions_are_about_the_file_before_the_call() {
    let place = place();
    place
        .run(&["delete", "k8s", "spec.containers", "spec.containers", "--dry-run"])
        .says(0, &["1 value in 1 file would change, 1 file has no such value"]);
    place
        .run(&[
            "set",
            "compose.yml",
            "services[*].image",
            "postgres:18",
            EVERY,
            "always",
            "--where",
            "services[*].image=postgres:17",
        ])
        .says(
            0,
            &["changed compose.yml (2 lines changed, 9 stay exactly as they are)\n"],
        );
    let expected = COMPOSE
        .replace("postgres:17", "postgres:18")
        .replace("\"no\"", "\"always\"");
    assert_eq!(place.read("compose.yml"), expected);
    place
        .run(&[
            "set",
            "k8s",
            "kind",
            "Job",
            "metadata.name",
            "x",
            "--where",
            "kind=CronJob",
        ])
        .says(
            0,
            &["2 values in 1 file changed, 1 file has no document with kind=CronJob\n"],
        );
    place
        .run(&[
            "set",
            "k8s/shop.yml",
            "kind",
            "Pod",
            "metadata.name",
            "x",
            "--where",
            "kind=Service",
        ])
        .says(
            0,
            &["changed k8s/shop.yml (2 lines changed, 13 stay exactly as they are)\n"],
        );
}

#[test]
fn calls_without_a_star_mean_the_same_as_before() {
    let text =
        "cors:\n  \"*\": {allow: 1}\n  a: {allow: 1}\nlist:\n  - {name: web, x: 1}\n  - {name: db, x: 1}\nkind: A\n";
    let place = Workplace::new(&[("a.yml", text), ("comment.yml", "# nothing yet\n")]);
    place.run(&["set", "comment.yml", "a", "1", "--where", "b=1"]).expect(
        2,
        "",
        &["error: comment.yml: no document has b=1\n"],
    );
    place
        .run(&["set", "comment.yml", "a", "1", "--without", "a"])
        .says(0, &["comment.yml:2  a  new\n"]);
    for (arguments, old, new) in [
        (
            vec!["set", "a.yml", "cors.*.allow", "2"],
            "\"*\": {allow: 1}",
            "\"*\": {allow: 2}",
        ),
        (
            vec!["set", "a.yml", "/cors/*/allow", "2"],
            "\"*\": {allow: 1}",
            "\"*\": {allow: 2}",
        ),
        (
            vec!["set", "a.yml", "list[name=db].x", "2", "--where", "kind=A"],
            "db, x: 1",
            "db, x: 2",
        ),
        (vec!["delete", "a.yml", "cors.*"], "  \"*\": {allow: 1}\n", ""),
        (
            vec!["set", "a.yml", "b.*.c", "2", "--create"],
            "kind: A\n",
            "kind: A\nb:\n  \"*\":\n    c: 2\n",
        ),
        (vec!["set", "a.yml:3", "2"], "a: {allow: 1}", "a: {allow: 2}"),
    ] {
        place.write("a.yml", text);
        place.run(&arguments).says(0, &["changed a.yml ("]);
        assert_eq!(place.read("a.yml"), text.replace(old, new), "{arguments:?}");
    }
}

/// Numbers that look random and are the same in each run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) as usize % end
    }

    fn pick<'text>(&mut self, texts: &[&'text str]) -> &'text str {
        let number = self.below(texts.len());
        texts.get(number).copied().unwrap_or_default()
    }

    /// Services in many forms, with gaps, comments, aliases and values that stop a change.
    fn services(&mut self) -> String {
        let mut text = self.pick(&["services:\n", "# top\nservices: # all\n\n"]).to_string();
        for name in ["a", "b.c", "\"d e\"", "f"].iter().take(1 + self.below(4)) {
            let entry = self.pick(&[
                "",
                " {}",
                " {x: 1, y: [1, 2]}",
                " {x: 'one', # c\n    z: 1}",
                "\n    y: 1 # c\n    x: \"two\" # d",
                "\n    # above\n    x: |\n      one\n      two\n    y: 1",
                "\n    x: >-\n      one two\n\n    # below",
                "\n    y:\n      x: 1",
                "\n    x:\n    y: 2",
                "\n    x: &x 1\n    y: *x",
                "\n    x: [1, 2] # e",
                " &s\n    x: 5\n    y: 6",
            ]);
            // an anchor may stand here only once to be clear
            let entry = if text.contains(" &") && entry.contains('&') {
                " *s"
            } else {
                entry
            };
            let entry = if entry == " *s" && !text.contains("&s\n") {
                " {y: 1}"
            } else {
                entry
            };
            text += &format!("  {name}:{entry}\n{}", self.pick(&["", "\n", "\n  # between\n"]));
        }
        text + self.pick(&["", "x: 0\n", "# end\n"])
    }
}

#[test]
fn one_call_does_the_same_as_one_call_for_each_path() {
    let mut numbers = Numbers(7);
    let (mut changed, mut stopped) = (0, 0);
    for round in 0..120 {
        let text = numbers.services();
        let place = Workplace::new(&[("one.yml", &text), ("each.yml", &text)]);
        let (path, is_any_depth) = if numbers.below(3) == 0 {
            ("[**].x", true)
        } else {
            ("services[*].x", false)
        };
        let value = numbers.pick(&["1", "two", "[a, b]", "~", "one three", "a\nb\n"]);
        let is_set = numbers.below(3) > 0;
        let entries = place.run(&[
            "get",
            "--path",
            "each.yml",
            if is_any_depth { path } else { "services[*]" },
        ]);
        let own = place.run(&["get", "--path", "each.yml", path]).output;
        let mut paths: Vec<String> = entries.output.lines().map(str::to_string).collect();
        if !is_any_depth {
            paths.iter_mut().for_each(|path| path.push_str(".x"));
        }
        if !is_set {
            paths.retain(|path| own.lines().any(|line| line == path));
            paths.reverse();
        }
        let one = if is_set {
            place.run(&["set", "one.yml", path, value])
        } else {
            place.run(&["delete", "one.yml", path])
        };
        let each: Vec<_> = paths
            .iter()
            .map(|path| match is_set {
                true => place.run(&["set", "each.yml", path, value, "--create"]),
                false => place.run(&["delete", "each.yml", path]),
            })
            .collect();
        let context = format!("round {round}: {path} {value:?} in\n{text}{}", one.messages);
        if one.code == 0 {
            changed += 1;
            // an alias is no place of its own
            assert!(
                each.iter()
                    .all(|ran| ran.code == 0 || ran.messages.contains("from the alias")),
                "{context}"
            );
            assert_eq!(place.read("one.yml"), place.read("each.yml"), "{context}");
        } else {
            stopped += 1;
            assert_eq!(place.read("one.yml"), text, "{context}");
            assert!(paths.is_empty() || each.iter().any(|ran| ran.code != 0), "{context}");
        }
    }
    assert!(changed > 60 && stopped > 10, "{changed} changed, {stopped} stopped");
}

#[test]
fn conditions_and_their_opposites_change_every_entry_once() {
    let mut numbers = Numbers(11);
    for round in 0..40 {
        let text = numbers.services();
        let place = Workplace::new(&[("a.yml", &text)]);
        let all = place.run(&["get", "--path", "a.yml", "services[*]"]).output;
        for condition in ["services[*].x=1", "services[*].y=2", "services[*].x=two"] {
            let half = |flag| {
                place
                    .run(&["get", "--path", "a.yml", "services[*]", flag, condition])
                    .output
            };
            let (with, without) = (half("--where"), half("--without"));
            let mut both: Vec<_> = with.lines().chain(without.lines()).collect();
            both.sort_unstable();
            let mut all: Vec<_> = all.lines().collect();
            all.sort_unstable();
            assert_eq!(both, all, "round {round}: {condition} in\n{text}");
        }
    }
}

#[test]
fn one_item_with_two_names_is_deleted_once() {
    let list = "l:\n  - a\n  - b\n  - c\n  - d\n  - e\n";
    for (paths, left) in [
        (["l[2]", "/l/2"], "abde"),
        (["/l/2", "l[2]"], "abde"),
        (["/l/1", "l[2]"], "ade"),
        (["l[1]", "/l/2"], "ade"),
        (["l[1]", "l[3]"], "ace"),
    ] {
        let place = Workplace::new(&[("a.yml", list), ("b/a.yml", list)]);
        for file in ["a.yml", "b"] {
            let shown = place.run(&["delete", file, paths[0], paths[1]]);
            assert_eq!(shown.code, 0, "{}", shown.messages);
        }
        let expected: String = left.chars().map(|item| format!("  - {item}\n")).collect();
        for file in ["a.yml", "b/a.yml"] {
            assert_eq!(place.read(file), format!("l:\n{expected}"), "{file} without {paths:?}");
        }
    }
}

#[test]
fn a_new_key_at_every_entry_names_a_close_one_once() {
    let text = "services:\n  a: {image: x, deploy: {replicas: 1}}\n  b: {image: y, deploy: {replicas: 1}}\n";
    for (path, known) in [
        ("services[*].images", Some("services[*].image")),
        ("services[*].deploy.replica", Some("services[*].deploy.replicas")),
        ("services[*].init", None),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let ran = place.run(&["set", "a.yml", path, "z"]);
        let shown = known.map(|known| format!("note: a.yml: there is {known} already\n"));
        assert_eq!(ran.code, 0, "{}", ran.messages);
        assert_eq!(ran.messages.matches("already").count(), usize::from(known.is_some()));
        assert!(ran.messages.contains(&shown.unwrap_or_default()), "{}", ran.messages);
        assert_eq!(place.read("a.yml").matches(": z").count(), 2);
    }
}

#[test]
fn the_tip_for_an_entry_that_cannot_change_fits_the_file() {
    let place = Workplace::new(&[
        (
            "api.yml",
            "paths:\n  /a:\n    summary: S\n    get: {responses: {200: x}}\n",
        ),
        (
            "k8s.yml",
            "kind: Deployment\nspec: {a: {b: 1}}\n---\nkind: Service\nspec: {a: x}\n",
        ),
    ]);
    let set = ["set", "api.yml", "paths[*][*].responses.429", "y"];
    let ran = place.run(&set);
    ran.says(2, &["such as --where 'paths[*][*].responses'\n"]);
    assert!(!ran.messages.contains("Deployment"), "{}", ran.messages);
    place
        .run(&[&set[..], &["--where", "paths[*][*].responses"]].concat())
        .says(0, &[]);
    let set = ["set", "k8s.yml", "spec[*].b", "2", "--create"];
    place.run(&set).says(2, &["such as --where kind=Deployment\n"]);
}

#[test]
fn a_value_from_a_merge_key_can_change_for_one_entry() {
    let shared = "a: &a {x: 1}\nb:\n  c:\n    <<: *a\n";
    let place = Workplace::new(&[
        ("one.yml", shared),
        ("two.yml", &format!("z: 1\n---\n{shared}")),
        ("alias.yml", "a: &a {x: 1}\nb: *a\n"),
    ]);
    for (arguments, tip) in [
        (vec!["set", "one.yml", "b.c.x", "2"], "ymlio edit one.yml b.c opens b.c"),
        (
            vec!["set", "two.yml", "b.c.x", "2"],
            "ymlio edit two.yml b.c --document 2 opens b.c",
        ),
    ] {
        place.run(&arguments).says(2, &["change it at the anchor &a", tip]);
    }
    for arguments in [["set", "alias.yml", "b.x", "2"], ["set", "-", "b.c.x", "2"]] {
        let ran = place.run_with(shared, &arguments);
        ran.says(2, &["change it at the anchor &a"]);
        assert!(!ran.messages.contains("ymlio edit"), "{}", ran.messages);
    }
    let ran = place.run(&["delete", "one.yml", "b.c.x"]);
    assert!(!ran.messages.contains("ymlio edit"), "{}", ran.messages);
}

#[test]
fn a_new_item_in_the_middle_of_a_list_gets_the_whole_command() {
    let place = Workplace::new(&[("a.yml", "- l: [a, b]\n")]);
    for (path, position) in [("[0].l[+1]", 1), ("[0].l[0+]", 1), ("[0].l[1+]", 2)] {
        for (value, shown) in [
            ("x", "\"x\""),
            ("9", "9"),
            ("true", "true"),
            ("x, y", "\"x, y\""),
            ("[1, 2]", "[1, 2]"),
            ("5 # c", "5"),
            ("[1, 2] # c", "[1, 2]"),
        ] {
            let patch = format!("[{{op: add, path: /0/l/{position}, value: {shown}}}]");
            let command = format!("echo '{patch}' | ymlio patch a.yml -\n");
            place.run(&["set", "a.yml", path, value]).says(2, &[&command]);
            let ran = place.run_with(&patch, &["patch", "a.yml", "-", "--dry-run"]);
            ran.says(0, &["1 line changed"]);
            let is_there = [value.to_string(), shown.to_string()]
                .iter()
                .any(|item| ran.output.contains(&format!(" {item}")));
            assert!(is_there, "{}", ran.output);
        }
    }
    // the same document, only a trial, a number as a text, and a sign that echo would read
    for (arguments, command) in [
        (
            vec!["9", "--document", "2", "--dry-run"],
            "value: 9}]' | ymlio patch a.yml - --document 2 --dry-run\n",
        ),
        (vec!["9", "--text"], "value: \"9\"}]' | ymlio patch a.yml -\n"),
        (vec!["{{ x }}"], "value: \"{{ x }}\"}]' | ymlio patch a.yml -\n"),
        (vec!["\"{{ x }}\""], "value: \"{{ x }}\"}]' | ymlio patch a.yml -\n"),
        (vec!["'{{ x }}'"], "value: \"{{ x }}\"}]' | ymlio patch a.yml -\n"),
        (vec!["9", "--where", "[0].l"], "value: 9}]' | ymlio patch a.yml -\n"),
        (
            vec!["a\\b"],
            "printf '%s\\n' '[{op: add, path: /0/l/1, value: \"a\\\\b\"}]' | ymlio patch a.yml -\n",
        ),
    ] {
        let ran = place.run(&[&["set", "a.yml", "[0].l[+1]"], &arguments[..]].concat());
        assert!(ran.code == 2 && ran.messages.contains(command), "{}", ran.messages);
    }
    // `patch` has no --where, so it gets the document
    let documents = "kind: A\nl: [1, 2]\n---\nkind: B\nmetadata: {name: n}\nl: [1, 2]\n---\nkind: A\nl: [1, 2]\n";
    place.write("d.yml", documents);
    let ask = |condition: &str| place.run(&["set", "d.yml", "l[+1]", "9", "--where", condition]);
    ask("kind=B").says(2, &["value: 9}]' | ymlio patch d.yml - --document B/n\n"]);
    for condition in ["kind=A", "kind=C"] {
        let ran = ask(condition);
        assert!(!ran.messages.contains("echo"), "{}", ran.messages);
        ran.says(2, &["add in a JSON Patch"]);
    }
    // no safe command for these
    for value in ["a: b", "- x", "*x", "&a b", "[{{ a }}]", "{a: {{ b }}}"] {
        let ran = place.run(&["set", "a.yml", "[0].l[+1]", value]);
        assert!(
            ran.code == 2 && !ran.messages.contains("VALUE") && !ran.messages.contains("echo"),
            "{}",
            ran.messages
        );
        ran.says(2, &["add in a JSON Patch"]);
    }
    for (arguments, tip) in [
        (vec!["get", "a.yml", "[0].l[+1]"], "add in a JSON Patch"),
        (vec!["set", "a.yml", "[0].\"x y\"[+1]", "x"], "add in a JSON Patch"),
        (
            vec!["set", "a.yml", "[0].l[=b]", "x"],
            "[name=web] is the item with this name",
        ),
    ] {
        place.run(&arguments).says(2, &[tip]);
    }
}

const DEEPER: &str = "services:\n  a:\n    image: x:1\n    deploy: {labels: {t: 1}}\n  b:\n    image: y:1\n";

#[test]
fn a_question_is_answered_although_its_key_is_also_deeper() {
    let third = format!("{DEEPER}  c:\n    image: z:1\n    labels: {{t: 2}}\n");
    let place = Workplace::new(&[
        ("lab.yml", DEEPER),
        ("three.yml", &third),
        ("k/a.yml", DEEPER),
        ("k/b.yml", DEEPER),
    ]);
    let deeper = "no entry here has [**].labels, but there is [**].deploy.labels\n";
    for (file, without, with, note) in [
        ("lab.yml", "x:1\ny:1\n", "", Some(deeper)),
        ("three.yml", "x:1\ny:1\n", "z:1\n", None),
        ("k", "x:1\ny:1\nx:1\ny:1\n", "", Some(deeper)),
    ] {
        for (flag, values) in [("--without", without), ("--where", with)] {
            let ran = place.run(&["get", file, "[**].image", flag, "[**].labels"]);
            let note = note.map(|note| format!("note: {file}: {note}"));
            assert_eq!((ran.code, ran.output.as_str()), (0, values), "{}", ran.messages);
            match note {
                Some(note) => assert!(ran.messages.starts_with(&note), "{}", ran.messages),
                None => assert_eq!(ran.messages, ""),
            }
            let paths = place.run(&["paths", file, "[**].image", flag, "[**].labels"]);
            assert_eq!((paths.code, &paths.messages), (0, &ran.messages));
            assert_eq!(paths.output.lines().count(), values.lines().count());
        }
    }
    // the same with a value, and only one note for it
    let ran = place.run(&["get", "lab.yml", "[**].image", "--without", "[**].t=1"]);
    ran.expect(
        0,
        "x:1\ny:1\n",
        &["note: lab.yml: no entry here has [**].t=1, but there is [**].deploy.labels.t=1\n"],
    );
    assert_eq!(ran.messages.lines().count(), 1);
}

#[test]
fn a_change_with_a_deeper_key_keeps_the_question_in_its_tip() {
    let ask = |place: &Workplace, start: &[&str], end: &[&str]| {
        let ran = place.run(&[start, &["--without", "[**].labels"], end].concat());
        assert_eq!((ran.code, ran.output.as_str()), (2, ""), "{}", ran.messages);
        let tips = ran.messages.lines().filter_map(|line| line.strip_prefix("  tip: "));
        tips.map(str::to_string).collect::<Vec<_>>()
    };
    let take_away = "take this --without away if that is right";
    let place = Workplace::new(&[("lab.yml", DEEPER), ("k/a.yml", DEEPER), ("k/b.yml", DEEPER)]);
    for file in ["lab.yml", "k"] {
        let tips = ask(&place, &["set", file, "[**].image", "q"], &[]);
        let same = format!("ymlio set {file} 'services[*].image' q --without 'services[*].labels'");
        let deeper = format!("ymlio set {file} '[**].image' q --without '[**].deploy.labels'");
        assert_eq!(
            tips,
            [format!("if that is right: {same}"), format!("did you mean {deeper}")]
        );
        let tips = ask(&place, &["set", file, "[**].image", "*:2", "--tag"], &[]);
        assert_eq!(
            tips[0],
            format!("if that is right: {}", same.replace(" q ", " '*:2' --tag "))
        );
        let tips = ask(&place, &["delete", file, "[**].image"], &[]);
        assert_eq!((tips.len(), tips[0].as_str()), (2, take_away));
    }
    // --create would add the key at every entry of the other files
    assert_eq!(
        ask(&place, &["set", "k", "[**].image", "q"], &["--create"])[0],
        take_away
    );
    let same = [
        "set",
        "lab.yml",
        "services[*].image",
        "q",
        "--without",
        "services[*].labels",
    ];
    assert_eq!(place.run(&same).code, 0);
    assert_eq!(place.read("lab.yml"), DEEPER.replace("x:1", "q").replace("y:1", "q"));
    // [*] would mean other places here
    let lacking = format!("{DEEPER}  c: {{build: .}}\n");
    let elsewhere = format!("{DEEPER}jobs:\n  c: {{image: z}}\n");
    let at_top = format!("image: z\n{DEEPER}");
    // and services[*].labels would look like a typo of this one
    let close = DEEPER.replace("image: y:1", "image: y:1\n    label: q");
    for text in [lacking, elsewhere, at_top, close] {
        let place = Workplace::new(&[("a.yml", &text)]);
        assert_eq!(
            ask(&place, &["set", "a.yml", "[**].image", "q"], &[])[0],
            take_away,
            "{text}"
        );
    }
    let place = Workplace::new(&[("a.yml", DEEPER)]);
    let two = ["set", "a.yml", "[**].image", "q", "[**].deploy", "r"];
    assert_eq!(ask(&place, &two, &[])[0], take_away);
}

#[test]
fn a_question_that_finds_nothing_names_a_value_that_was_probably_meant() {
    let text = DEEPER.replace("image: ", "name: ");
    let place = Workplace::new(&[("lab.yml", &text), ("k/a.yml", &text), ("k/b.yml", &text)]);
    let tip = "--where 'services[*].name=x:1'\n";
    for (file, start) in [
        (
            "lab.yml",
            "note: lab.yml: nothing found, 2 entries looked at, did you mean ymlio ",
        ),
        ("k", "note: nothing found in 2 files, did you mean ymlio "),
    ] {
        for command in ["get", "paths"] {
            let ask = |condition| place.run(&[command, file, "services[*].name", "--where", condition]);
            let ran = ask("services[*].name=x");
            ran.expect(0, "", &[start, tip]);
            let changed = place.run(&["set", file, "services[*].name", "q", "--where", "services[*].name=x"]);
            changed.expect(2, "", &[tip]);
            // nothing is close to this one
            assert!(!ask("services[*].name=redis").messages.contains("did you mean"));
        }
    }
}

const THREE: &str = "kind: A\nn: 1\n---\nkind: B\nn: 2\n---\nkind: C\nn: 3\n";

#[test]
fn documents_that_without_leaves_out_are_counted_in_one_file_too() {
    let place = Workplace::new(&[
        ("k.yml", THREE),
        ("k/k.yml", THREE),
        ("two.yml", &format!("{THREE}---\nkind: D\n")),
    ]);
    for (file, count) in [("k.yml", 3), ("k", 3), ("two.yml", 3)] {
        for start in [vec!["set", file, "n", "x"], vec!["delete", file, "n"]] {
            let ran = place.run(&[&start[..], &["--without", "kind"]].concat());
            ran.expect(
                0,
                "",
                &[&format!("note: {file}: {count} documents are left out by --without\n")],
            );
        }
    }
    // none of them has the value
    let ran = place.run(&["set", "k.yml", "m", "x", "--without", "kind"]);
    ran.says(0, &["note: k.yml: 3 documents are left out by --without\n"]);
}

#[test]
fn a_template_that_is_left_out_does_not_count_as_a_file() {
    let template = "a: {{ x }}\n{{ if y }}\nb: 1\n{{ end }}\n";
    let place = Workplace::new(&[("f/t.yml", template), ("f/o.yml", "a: 1\n"), ("t/t.yml", template)]);
    for (arguments, message) in [
        (vec!["get", "f", "nope"], "error: the only file in f has no nope\n"),
        (vec!["set", "f", "nope", "1"], "error: the only file in f has no nope\n"),
        (vec!["delete", "f", "nope"], "error: the only file in f has no nope\n"),
        (
            vec!["set", "f", "nope[*].x", "1"],
            "error: the only file in f has no nope\n",
        ),
        (
            vec!["set", "f", "a", "2", "--where", "b=1"],
            "error: the only file in f has no document with b=1\n",
        ),
        (
            vec!["set", "t", "nope", "1"],
            "error: no file in t could be looked at\n",
        ),
        (
            vec!["delete", "t", "a", "--where", "b=1"],
            "error: no file in t could be looked at\n",
        ),
        (
            vec!["set", "t", "nope[*].x", "1"],
            "error: no file in t could be looked at\n",
        ),
    ] {
        place.run(&arguments).expect(2, "", &[message]);
    }
    let same = place.run(&["set", "f", "a", "1", "--without", "a"]);
    same.says(0, &["nothing to change in 1 file\n"]);
}

#[test]
fn conditions_are_named_in_words() {
    let text = "kind: Service\nspec: {x: 1}\n---\nkind: Deployment\nspec: {x: 2}\n---\nkind: Job\n";
    let place = Workplace::new(&[("n.yml", text), ("k/n.yml", text), ("k/o.yml", "kind: Service\n")]);
    let (where_, without) = (["--where", "kind=Deployment"], ["--without", "kind=Service"]);
    for file in ["n.yml", "k"] {
        for (conditions, message) in [
            (vec![where_], "no document with kind=Deployment has spec.paused\n"),
            (
                vec![without],
                "none of the documents without kind=Service has spec.paused\n",
            ),
            (
                vec![where_, without],
                "no document with kind=Deployment and without kind=Service has spec.paused\n",
            ),
            (
                vec![without, ["--without", "kind=Job"]],
                "none of the documents without kind=Service or kind=Job has spec.paused\n",
            ),
        ] {
            let conditions = conditions.concat();
            place
                .run(&[&["set", file, "spec.paused", "1"], &conditions[..]].concat())
                .says(2, &[message]);
            place
                .run(&[&["delete", file, "spec.paused"], &conditions[..]].concat())
                .says(2, &[message]);
        }
    }
    let gone = place.run(&["set", "k", "spec.x", "1", "--where", "kind=Pod", "--without", "spec.y"]);
    gone.says(
        2,
        &["none of the 2 files has a document with kind=Pod and without spec.y\n"],
    );
}

#[test]
fn one_note_counts_the_documents_of_a_file_that_lack_the_value() {
    let lacking = "---\nkind: A\nspec: {y: 1}\n".repeat(7);
    let text = format!("kind: A\nspec: {{x: 1}}\n{lacking}---\nkind: B\nspec: {{y: 1}}\n");
    let place = Workplace::new(&[
        ("d.yml", &text),
        ("one.yml", "kind: A\nspec: {x: 1}\n---\nkind: A\nspec: {}\n"),
    ]);
    let ask = |start: &[&str]| place.run(&[start, &["--where", "kind=A", "--dry-run"]].concat());
    let ran = ask(&["set", "d.yml", "spec.x", "5"]);
    ran.says(
        0,
        &["note: d.yml: 7 documents with kind=A have no spec.x and stay as they are\n"],
    );
    assert_eq!(ran.messages.matches("note: ").count(), 1);
    ask(&["set", "one.yml", "spec.x", "5"]).says(
        0,
        &["note: one.yml: 1 document with kind=A has no spec.x and stays as it is\n"],
    );
    for file in ["d.yml", "one.yml"] {
        assert!(!ask(&["delete", file, "spec.x"]).messages.contains("note: "));
    }
    let two = ask(&["set", "d.yml", "spec.x", "5", "spec.y", "2"]);
    two.says(
        0,
        &[
            // the other value changes them
            "7 documents with kind=A have no spec.x\n",
            "1 document with kind=A has no spec.y\n",
        ],
    );
    assert!(!two.messages.contains("--create"));
    let folder = Workplace::new(&[("k/a.yml", "kind: A\nx: 1\n"), ("k/b.yml", "kind: A\ny: 1\n")]);
    let two = folder.run(&["set", "k", "x", "5", "y", "2", "--where", "kind=A"]);
    two.says(
        0,
        &[
            "note: k/a.yml has no y, --create adds it\n",
            "note: k/b.yml has no x, --create adds it\n",
            "2 values in 2 files changed",
        ],
    );
}

/// Runs the first command of ymlio in the tips, as somebody would copy it.
#[track_caller]
fn run_tip(place: &Workplace, messages: &str) -> workplace::Ran {
    let (_, tips) = messages.split_once("  tip: ").unwrap_or_default();
    let (_, command) = tips.split_once("ymlio ").unwrap_or_default();
    let mut words = Vec::new();
    for (number, part) in command.lines().next().unwrap_or_default().split('\'').enumerate() {
        // every second part stands in quotes
        if number % 2 == 1 {
            words.push(part);
        } else {
            words.extend(part.split_whitespace());
        }
    }
    place.run(&words)
}

#[test]
fn a_tip_corrects_the_same_typo_in_path_and_condition() {
    let text =
        "kind: A\nspec: {replicas: 1, paused: true}\nservices:\n  a: {image: x, tag: 1}\n  b: {image: y, tag: 2}\n";
    let files = [("a.yml", text), ("k/a.yml", text), ("k/b.yml", text)];
    for file in ["a.yml", "k"] {
        for (path, conditions) in [
            ("spec.replica", vec!["--where", "spec.replica"]),
            ("spec.replica", vec!["--where", "spec.replica=1"]),
            ("spec.replica", vec!["--where=spec.replica=1"]),
            ("sepc.replicas", vec!["--where", "sepc.paused=true"]),
            ("servces[*].image", vec!["--where", "servces[*].tag=1"]),
            ("services[*].imgae", vec!["--without", "services[*].imgae=x"]),
            (
                "spec.replica",
                vec!["--where", "spec.replica", "--where=spec.replica=1"],
            ),
        ] {
            for start in [vec!["get"], vec!["paths"], vec!["set"], vec!["delete"]] {
                let place = Workplace::new(&files);
                let value = if start == ["set"] { vec!["9"] } else { vec![] };
                let ran = place.run(&[&start[..], &[file, path], &value, &conditions].concat());
                ran.says(2, &["did you mean ymlio "]);
                let ran = run_tip(&place, &ran.messages);
                assert!(ran.code == 0 && !ran.messages.contains("nothing "), "{}", ran.messages);
            }
        }
    }
    // two letters in the wrong order in a short key
    let web = "services:\n  web: {image: a, restart: always}\n";
    for file in ["c.yml", "f"] {
        for path in ["services.wbe.image", "services.web.image"] {
            let place = Workplace::new(&[("c.yml", web), ("f/a.yml", "kind: A\n"), ("f/c.yml", web)]);
            let ran = place.run(&["set", file, path, "x", "--where", "services.wbe.restart=always"]);
            let right = "services.web.image x --where services.web.restart=always\n";
            ran.says(2, &[&format!("did you mean ymlio set {file} {right}")]);
            let ran = run_tip(&place, &ran.messages);
            assert!(ran.code == 0 && ran.messages.contains("changed"), "{}", ran.messages);
        }
    }
    let place = Workplace::new(&[("c.yml", web), ("f/a.yml", "kind: A\n"), ("f/c.yml", web)]);
    for file in ["c.yml", "f"] {
        let end = "'services[*].restart'";
        let condition = "--where services.web.restart=always\n";
        let change = |command: &[&str]| place.run(&[command, &["--where", "services.wbe.restart=always"]].concat());
        let ran = change(&["set", file, "services[*].restart", "no"]);
        ran.says(2, &[&format!("did you mean ymlio set {file} {end} no {condition}")]);
        let ran = change(&["delete", file, "services[*].restart"]);
        ran.says(0, &[&format!("did you mean ymlio delete {file} {end} {condition}")]);
        // the tip comes once, also if two paths need it
        for (command, first, code) in [
            ("set", "services[*].image", 2),
            ("delete", "services.web.image", 2),
            ("delete", "services[*].image", 0),
        ] {
            let value = if command == "set" { &["no"][..] } else { &[] };
            let ran = change(&[&[command, file, first][..], value, &["services[*].restart"], value].concat());
            ran.says(
                code,
                &[&format!(
                    "{end} {}{condition}",
                    if command == "set" { "no " } else { "" }
                )],
            );
            assert_eq!(ran.messages.matches("did you mean").count(), 1, "{}", ran.messages);
        }
        // a wrong key is the stronger reason than a value that no document has
        for path in ["services[*].restart", "services.web.restart"] {
            let ran = place.run(&[
                "set",
                file,
                path,
                "no",
                "--where",
                "services.web.image=a",
                "--where",
                "services.wbe.image=a",
            ]);
            ran.says(
                2,
                &[
                    "did you mean ymlio set ",
                    "--where services.web.image=a --where services.web.image=a\n",
                ],
            );
        }
    }
    let words = [
        "delete",
        "-",
        "services[*].restart",
        "--where",
        "services.wbe.restart=always",
    ];
    let expected =
        "note: standard input: did you mean ymlio delete - 'services[*].restart' --where services.web.restart=always\n";
    place.run_with(web, &words).says(0, &[expected]);
    // another typo in the condition gets a tip of its own
    let place = Workplace::new(&files);
    let ran = place.run(&["get", "a.yml", "spec.replicas", "--where", "spec.pausd=true"]);
    ran.says(
        2,
        &["did you mean ymlio get a.yml spec.replicas --where spec.paused=true\n"],
    );
}

#[test]
fn an_example_for_an_entry_that_cannot_change_leaves_it_out() {
    let map_of_others = "s:\n  a: {e: {A: 1}}\n  b: {e: [B]}\n  c: {i: z}\n";
    let place = Workplace::new(&[
        ("map.yml", map_of_others),
        ("deep.yml", "s:\n  a:\n    sum: S\n    get: {r: {200: x}}\n"),
        ("same.yml", "kind: Deployment\ns: {a: {b: 1}, c: x}\n"),
        (
            "kinds.yml",
            "kind: Job\ns: {a: x}\n---\nkind: Service\ns: {a: {b: 1}}\n",
        ),
    ]);
    for (file, path) in [("map.yml", "s[*].e[+]"), ("same.yml", "s[*].b")] {
        let ran = place.run(&["set", file, path, "9"]);
        ran.says(2, &["tip: leave it out with --where or --without\n"]);
    }
    for (file, path, example) in [
        ("deep.yml", "s[*][*].r.429", "--where 's[*][*].r'\n"),
        ("kinds.yml", "s[*].b", "--where kind=Service\n"),
    ] {
        let set = ["set", file, path, "9"];
        place.run(&set).says(
            2,
            &[&format!("leave it out with --where or --without, such as {example}")],
        );
        let condition = example.trim_end().trim_start_matches("--where ").trim_matches('\'');
        place.run(&[&set[..], &["--where", condition]].concat()).says(0, &[]);
    }
}

#[test]
fn a_problem_names_the_line_of_the_file_and_not_of_the_new_text() {
    let entries: String = (0..40).map(|number| format!("  e{number}:\n    image: i\n")).collect();
    let last = 1 + 1 + 80 + 1;
    let place = Workplace::new(&[
        ("few.yml", "x: &x {tag: 0}\ns:\n  a:\n    image: i\n  b: {<<: *x}\n"),
        ("many.yml", &format!("x: &x {{tag: 0}}\ns:\n{entries}  b: {{<<: *x}}\n")),
    ]);
    for (file, line) in [("few.yml", 5), ("many.yml", last)] {
        let ran = place.run(&["set", file, "s[*].tag", "1"]);
        ran.says(
            2,
            &[&format!(
                "s.b.tag comes from the alias on line {line}, change it at the anchor &x on line 1\n"
            )],
        );
    }
}

#[test]
fn a_quoted_star_is_a_key_and_no_tip_goes_further() {
    let text = "\"*\":\n  - a\nb: [1]\n";
    let place = Workplace::new(&[("s.yml", text), ("k/s.yml", text)]);
    for file in ["s.yml", "k"] {
        let delete = ["delete", file, "\"*\"[*]"];
        place.run(&delete).says(0, &["*[0]  removed"]);
        let again = place.run(&delete);
        assert!(
            again.code == 0 && !again.messages.contains("[*][*]"),
            "{}",
            again.messages
        );
        for start in [vec!["get"], vec!["paths"], vec!["set"]] {
            let value = if start == ["set"] { vec!["1"] } else { vec![] };
            for path in ["\"*\"[*]", "\"*\"[*].x"] {
                let ran = place.run(&[&start[..], &[file, path], &value].concat());
                assert!(!ran.messages.contains("[*][*]"), "{}", ran.messages);
            }
        }
        let ran = place.run(&["delete", file, "b[*]", "--where", "\"*\"[*]"]);
        assert!(!ran.messages.contains("[*][*]"), "{}", ran.messages);
    }
    assert_eq!(place.read("s.yml"), "\"*\": []\nb: [1]\n");
    // without quotes it can be the star of another program
    let place = Workplace::new(&[("a.yml", "s: {a: {i: x}}\n")]);
    place
        .run(&["get", "a.yml", "s.*.i"])
        .says(2, &["ymlio get a.yml 's[*].i'\n"]);
    place
        .run(&["get", "a.yml", "s", "--where", "s.*.i=x"])
        .says(2, &["--where 's[*].i=x'\n"]);
}

#[test]
fn the_tip_for_a_merge_key_opens_the_place_of_the_problem() {
    let place = Workplace::new(&[
        (
            "two.yml",
            "web: {restart: \"no\"}\n---\nbase: &base {restart: always}\nweb:\n  <<: *base\n",
        ),
        ("names.yml", "x: {y: &b {r: 1}}\nweb: {r: 1}\nmyweb:\n  <<: *b\n"),
    ]);
    let ran = place.run(&["set", "two.yml", "web.restart", "never", "--all-documents"]);
    ran.says(2, &["ymlio edit two.yml web --document 2 opens web,"]);
    let ran = place.run(&["set", "names.yml", "[*].r", "2"]);
    ran.says(
        2,
        &[
            "myweb.r comes from the alias",
            "ymlio edit names.yml myweb opens myweb,",
        ],
    );
}

#[test]
fn a_new_key_in_several_documents_names_the_known_one_too() {
    let one = "kind: A\nspec: {replicas: 1, t: {entity_id: 1}}\n";
    let text = format!("{one}---\n{one}---\nkind: B\nspec: {{replica: 1}}\nentity_id: 1\n");
    let place = Workplace::new(&[("m.yml", &text)]);
    for (path, conditions, known) in [
        ("spec.replica", vec!["--without", "spec.replica"], Some("spec.replicas")),
        ("entity_id", vec!["--without", "entity_id"], Some("spec.t.entity_id")),
        (
            "entity_id",
            vec!["--where", "kind=A", "--create"],
            Some("spec.t.entity_id"),
        ),
        // whoever writes --create knows that it is new
        ("spec.replica", vec!["--where", "kind=A", "--create"], None),
        ("spec.other", vec!["--where", "kind=A", "--create"], None),
    ] {
        let ran = place.run(&[&["set", "m.yml", path, "2", "--dry-run"], &conditions[..]].concat());
        assert_eq!(
            (ran.code, ran.messages.matches(" already\n").count()),
            (0, usize::from(known.is_some()))
        );
        if let Some(known) = known {
            ran.says(0, &[&format!("note: m.yml: there is {known} already\n")]);
        }
    }
}

#[test]
fn a_new_key_in_a_merged_map_does_not_stop_the_other_entries() {
    let text = "services:\n  web: &web\n    image: a\n  worker:\n    <<: *web\n    command: run\n";
    let place = Workplace::new(&[("c.yml", text)]);
    let set = ["set", "c.yml", "services[*].restart", "always"];
    let changed = "c.yml:4  services.web.restart     new\nc.yml:8  services.worker.restart  new\n";
    place.run(&set).expect(0, "", &[changed]);
    let expected = text
        .replace("image: a\n", "image: a\n    restart: always\n")
        .replace("command: run\n", "command: run\n    restart: always\n");
    assert_eq!(place.read("c.yml"), expected);
    // a key that is really there through the alias still stops
    let shared = place.run_with(
        "a: &a {x: {k: 1}}\nb: {<<: *a}\n",
        &["set", "-", "[*].x.new", "1", "--create"],
    );
    shared.says(2, &["b.x comes from the alias on line 2"]);
}

/// Entry by entry, this takes most of a minute.
#[test]
fn a_refused_delete_with_a_star_is_fast() {
    let anchor = |number: usize| if number == 300 { "&x " } else { "" };
    let entry = |number: usize| format!("  s{number}:\n    k: 1\n    a: {}1\n", anchor(number));
    let text = format!("l:\n{}u: *x\n", (0..2500).map(entry).collect::<String>());
    let place = Workplace::new(&[("c.yml", &text)]);
    let start = std::time::Instant::now();
    let refused = place.run(&["delete", "c.yml", "l[*].a"]);
    refused.expect(
        2,
        "",
        &["l.s300.a cannot be deleted: line 7502 uses the anchor &x in it"],
    );
    assert!(start.elapsed().as_secs() < 15, "{:?}", start.elapsed());
}

/// Many entries change in pieces, and each piece alone does not know what the alias brings.
#[test]
fn a_map_from_a_merge_key_is_not_hidden_by_a_new_one() {
    let entries: String = (0..12).map(|number| format!("  s{number}:\n    <<: *base\n")).collect();
    let text = format!("x: &base\n  deploy: {{memory: 4G}}\ns:\n  first: {{i: 1}}\n{entries}  last: {{i: 1}}\n");
    let place = Workplace::new(&[("c.yml", &text)]);
    let ran = place.run(&["set", "c.yml", "s[*].deploy.replicas", "2", "--create"]);
    ran.expect(
        2,
        "",
        &["s.s0.deploy comes from the alias on line 6, change it at the anchor &base"],
    );
    assert_eq!(place.read("c.yml"), text);
}

#[test]
fn notes_and_errors_have_the_lines_of_the_file_if_many_entries_change() {
    let few = "s:\n  a: &a\n    i: 1\n  b:\n    <<: *a\n  c:\n    <<: *a\n";
    let more: String = (1..9).map(|number| format!("  p{number}: {{i: 1}}\n")).collect();
    let files = [
        ("docs.yml", [few; 5].join("---\n")),
        (
            "one.yml",
            "s:\n  a: &a {i: 1}\n  b: {d: {<<: *a}, <<: *a}\n".to_string(),
        ),
        (
            "stop.yml",
            format!("z: &z {{i: 0}}\ns:\n  a:\n    <<: *z\n  b: *z\n{more}"),
        ),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (*name, text.as_str())).collect();
    let place = Workplace::new(&files);
    for (file, path, code, message) in [
        (
            "docs.yml",
            "s[*].k",
            0,
            "docs.yml: lines 5, 7, 13 and 7 more: the alias *a gets",
        ),
        ("one.yml", "s[*].d.k", 0, "one.yml: line 3: the alias *a gets"),
        ("stop.yml", "s[*].k", 2, "s.b comes from the alias on line 5, change it"),
    ] {
        place
            .run(&["set", file, path, "v", "--create", "-n"])
            .says(code, &[message]);
    }
}

#[test]
fn a_note_names_each_map_that_loses_a_key_to_a_new_one() {
    let start = "a: &a {}\nb: &b {d: {m: hunter2, c: 2}, p: [1]}\n";
    let two = format!("{start}c: {{<<: [*a, *b]}}\n");
    let chain = format!("{two}e: &e {{<<: [*a, *b]}}\nf:\n  g: {{<<: *e}}\n");
    let own = format!("{start}c: {{<<: [*a, *b], d: 1}}\ne: {{<<: [*b, *a]}}\nf: {{<<: *a}}\n");
    let inline = "a: &a {}\nc:\n  <<:\n    - *a\n    - d: 1\n";
    let services = "x: &x {}\ny: &y {logging: 1}\nservices:\n  one: &one {}\n  two: {<<: [*one, *y]}\n";
    let many: String = (0..9).map(|number| format!("c{number}: {{<<: [*a, *b]}}\n")).collect();
    let many = format!("{start}{many}");
    let without = "services[*].logging";
    let path = "a.d.m";
    let twice = format!("{start}c:\n  <<: *a\n  <<: *b\n");
    let hides = " from &b, because the new a.d hides it";
    for (text, change, expected) in [
        (
            &*two,
            vec!["[*].d.m", "3"],
            vec![format!("line 3: c no longer gets d{hides}")],
        ),
        (
            &two,
            vec![path, "3"],
            vec![format!("line 3: c no longer gets d{hides}")],
        ),
        (
            &two,
            vec!["a.p[+]", "x", path, "3"],
            vec!["line 3: c no longer gets d from &b, p from &b, because the new a.d, a.p hide them".into()],
        ),
        (
            &chain,
            vec![path, "3"],
            vec![
                format!("line 3: c no longer gets d{hides}"),
                format!("line 4: e no longer gets d{hides}"),
                format!("line 6: f.g no longer gets d{hides}"),
            ],
        ),
        (
            &twice,
            vec![path, "3"],
            vec!["line 3: c no longer gets d from &b in some programs, because the new a.d hides it".into()],
        ),
        (&own, vec![path, "3"], vec![]),
        (&two, vec!["a.n", "3"], vec![]),
        (&two, vec!["b.d.m", "3"], vec![]),
        (
            inline,
            vec!["a.d", "3"],
            vec!["line 2: c no longer gets d from the map on line 5, because the new a.d hides it".into()],
        ),
        (
            services,
            vec![without, "2", "--without", without],
            vec![
                "line 5: services.two no longer gets logging from &y, because the new services.one.logging hides it"
                    .into(),
            ],
        ),
        (
            &many,
            vec![path, "3"],
            (0..5)
                .map(|number| format!("line {}: c{number} no longer gets d{hides}", number + 3))
                .chain(["4 more maps no longer get a key that a new one hides".into()])
                .collect(),
        ),
    ] {
        let place = Workplace::new(&[("w.yml", text)]);
        let ran = place.run(&[vec!["set", "w.yml", "--create"], change.clone()].concat());
        ran.says(0, &[]);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
        let notes = ran.messages.lines().filter(|line| line.contains(" no longer get"));
        let expected: Vec<_> = expected.iter().map(|note| format!("note: w.yml: {note}")).collect();
        assert_eq!(notes.collect::<Vec<_>>(), expected, "{change:?} in {text}");
    }
}

#[test]
fn a_note_names_the_aliases_of_a_map_that_takes_in_the_changed_one() {
    let chain = "x: &x {r: 1}\na: &a {<<: *x}\nb: {<<: *a}\n";

    let list = "x: &x {r: 1}\na: &a [*x]\nb: {k: *a}\n";
    let own = "x: &x {r: 1}\na: &a {<<: *x, r: 2, s: 3}\nb: {<<: *a}\n";
    let later = "o: &o {r: 0}\nx: &x {r: 1}\na: &a {<<: [*o, *x]}\nb: {<<: *a}\n";
    for (text, change, expected) in [
        (chain, vec!["set", "w.yml", "x.r", "2"], vec![2, 3]),
        (chain, vec!["delete", "w.yml", "x.r"], vec![2, 3]),
        (chain, vec!["set", "w.yml", "x.new", "2"], vec![2, 3]),
        (list, vec!["set", "w.yml", "x.r", "2"], vec![2, 3]),
        (own, vec!["set", "w.yml", "x.r", "3"], vec![2]),
        (own, vec!["delete", "w.yml", "x.r"], vec![2]),
        (own, vec!["set", "w.yml", "x.s", "2"], vec![2]),
        (own, vec!["set", "w.yml", "x.t", "2", "--create"], vec![2, 3]),
        (later, vec!["set", "w.yml", "x.r", "3"], vec![3]),
        (later, vec!["set", "w.yml", "x.t", "3", "--create"], vec![3, 4]),
    ] {
        let place = Workplace::new(&[("w.yml", text)]);
        let ran = place.run(&change);
        ran.says(0, &[]);
        let line = |line: &str| {
            let (line, _) = line.strip_prefix("note: w.yml: line ")?.split_once(": the alias *")?;
            line.parse::<usize>().ok()
        };
        let lines: Vec<_> = ran.messages.lines().filter_map(line).collect();
        assert_eq!(lines, expected, "{change:?} in {text}: {}", ran.messages);
    }
}

/// Notes have the lines of the file before the call.
#[test]
fn several_changes_in_one_call_name_the_lines_of_the_file() {
    let text = "a: &a {r: 1, s: 1, t: 1}\nb: 1\nc: {<<: *a}\nd: [*a]\n";
    let place = Workplace::new(&[("w.yml", text)]);
    let note = "note: w.yml: lines 3, 4: the alias *a gets the new value too\n";
    for change in [
        vec!["set", "w.yml", "b", "[1,\n2]", "a.r", "2", "--yaml", "-n"],
        vec!["set", "w.yml", "a.r", "{x: 1,\ny: 2}", "a.s", "2", "--yaml", "-n"],
        vec!["delete", "w.yml", "a.r", "b", "a.s", "-n"],
    ] {
        place.run(&change).says(0, &[note]);
    }
    let set = ["set", "w.yml", "b", "[1,\n2]", "c.r", "2", "--yaml"];
    let from_alias = "c.r comes from the alias on line 3, change it at the anchor &a on line 1";
    place.run(&set).says(2, &[from_alias]);
    // the alias moves up to the line of the dash before the note is written
    place.write("l.yml", "s:\n  - &x\n    k: 1\n  - k: 2\n    <<: *x\n");
    let note = "note: l.yml: line 5: the alias *x gets the new value too\n";
    place.run(&["delete", "l.yml", "s[*].k", "-n"]).says(0, &[note]);
    let block = "x:\n  a: 1\n  b: 1\ny: &y 1\nz: *y\n";
    place.write("w.yml", block);
    let refused = "y cannot be deleted: line 5 uses the anchor &y in it";
    place.run(&["delete", "w.yml", "x.a", "y"]).says(2, &[refused]);
    assert_eq!(place.read("w.yml"), block);
}

/// A move takes the old entry out before it writes the new one.
#[test]
fn a_move_names_the_lines_of_the_file() {
    let base = "base: &base {key: 1, other: 2}\na:\n  <<: *base\n  key: 1\nb: *base\n";
    let deep = "a:\n  k: 1\n  z: 2\nb: text\nx: &x {q: 1}\ny: *x\n";
    let place = Workplace::new(&[("a.yml", base), ("e.yml", deep)]);
    let note = "note: a.yml: lines 3, 5: the alias *base gets the new value too\n";
    for operations in [
        "[{op: remove, path: /a/key}, {op: move, from: /base/key, path: /base/key2}]",
        "[{op: move, from: /a/key, path: /base/key}]",
    ] {
        let ran = place.run_with(operations, &["patch", "-n", "a.yml", "-"]);
        ran.says(0, &[note]);
    }
    for (path, line) in [("/b/n", "4"), ("/y/n", "6")] {
        let operations = format!("[{{op: move, from: /a/k, path: {path}}}]");
        let ran = place.run_with(&operations, &["patch", "-n", "e.yml", "-"]);
        ran.says(2, &[&format!("line {line}")]);
    }
}

/// The file is written then, so these are the lines to look at.
#[test]
fn the_list_after_a_change_has_the_lines_of_the_new_file() {
    let text = "x:\n  a:\n    i: 1\n  b:\n    k: 1\n  c:\n    i: 1\n  d:\n    k: 1\n";
    let place = Workplace::new(&[("f.yml", text)]);
    let set = ["set", "f.yml", "x[*].k", "2"];
    // a script can read this one, and it stays as in 1.1.0
    place.write("k/f.yml", text);
    let trial = place.run(&["set", "k", "x[*].k", "2", "--create", "-n"]);
    trial.expect(
        0,
        "k/f.yml:4  x.a.k  new: 2\nk/f.yml:5  x.b.k  1 -> 2\nk/f.yml:9  x.c.k  new: 2\nk/f.yml:9  x.d.k  1 -> 2\n",
        &[],
    );
    let list = "f.yml:4   x.a.k  new\nf.yml:6   x.b.k  changed\nf.yml:9   x.c.k  new\nf.yml:11  x.d.k  changed\n";
    place.run(&set).expect(0, "", &[list]);
    let lines: Vec<String> = place.read("f.yml").lines().map(str::to_string).collect();
    assert!([4, 6, 9, 11].iter().all(|line| lines[line - 1] == "    k: 2"));
    // the second pair replaces what the first one has added
    place.write("f.yml", "x:\n  a:\n    i: {}\n  b:\n    i: {}\n");
    let gone = ["set", "f.yml", "x[*].i.n", "1", "x[*].i", "3", "--yaml"];
    let list = "f.yml:3  x.a.i.n  new\nf.yml:5  x.b.i.n  new\nf.yml:3  x.a.i    changed\nf.yml:5  x.b.i    changed\n";
    place.run(&gone).expect(0, "", &[list]);
    // an earlier pair moves the places of a later one, and a later one those of an earlier one
    place.write("f.yml", text);
    let two = [
        "set",
        "f.yml",
        "x[*].k",
        "2",
        "x[*].i",
        "{a: 1,\nb: 1}",
        "--yaml",
        "--create",
    ];
    let ran = place.run(&two);
    ran.says(0, &[]);
    let after = place.read("f.yml");
    let lines: Vec<&str> = after.lines().collect();
    for line in ran.messages.lines().filter_map(|line| line.strip_prefix("f.yml:")) {
        let (number, rest) = line.split_once(' ').unwrap();
        let key = rest.split_whitespace().next().unwrap().rsplit('.').next().unwrap();
        let found = lines[number.parse::<usize>().unwrap() - 1].trim_start();
        assert!(found.starts_with(&format!("{key}:")), "{line} is {found} in\n{after}");
    }
}

const ONE_REPLICA: &str = "kind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1\n";
const TWO_SERVICES: &str = "services:\n  web:\n    image: nginx:1.27\n    replicas: 1\n  db:\n    image: postgres:16\n    replicas: 1\n\
                    users:\n  - name: ada\n    id: 1\n  - name: bob\n    id: 2\n";

fn shop() -> Workplace {
    let service = "kind: Service\nmetadata: {name: web}\nspec:\n  port: 1\n";
    let both = format!("{ONE_REPLICA}---\n{}", ONE_REPLICA.replace("web", "api"));
    Workplace::new(&[
        ("a.yml", TWO_SERVICES),
        ("k/one.yml", ONE_REPLICA),
        ("k/two.yml", service),
        ("m.yml", &both),
    ])
}

/// The first run takes away what the condition or the path looks for.
#[test]
fn a_set_that_has_run_before_is_no_error() {
    for call in [
        "a.yml users[id=1].id 5",
        "a.yml users[name=ada].name eve",
        "a.yml users[name=ada].id 5 users[name=ada].name eve",
        "a.yml services.web.replicas 4 users[name=ada].name eve",
        "a.yml services[*].replicas 5 --where services[*].replicas=1",
        "a.yml services[*].replicas 5 --where services[*].replicas=1 --format json",
        "a.yml services.web.image nginx:1.29 --where services.web.image=nginx:1.27",
        "a.yml services[*].image *:9 --tag --where services[*].image=nginx:1.27",
        "k spec.replicas 5 --where spec.replicas=1",
        "k spec.replicas 5 --where kind=Deployment --where spec.replicas=1",
        "k/one.yml metadata.name shop --where metadata.name=web",
        "k/one.yml metadata.name shop --document Deployment/web",
    ] {
        let place = shop();
        let arguments: Vec<&str> = ["set"].into_iter().chain(call.split(' ')).collect();
        place.run(&arguments).says(0, &["changed"]);
        let after = place.all();
        let ran = place.run(&arguments);
        ran.says(0, &["this is done already, most likely by the same command"]);
        assert_eq!(ran.messages.matches("done already").count(), 1, "{}", ran.messages);
        assert_eq!(place.all(), after, "{call}");
    }
}

#[test]
fn a_set_that_finds_nothing_stays_an_error() {
    for call in [
        // nothing has the new value
        "a.yml users[id=7].id 5",
        "a.yml services[*].replicas 5 --where services[*].replicas=7",
        "k spec.replicas 5 --where spec.replicas=7",
        "k/one.yml metadata.name shop --document Deployment/api",
        // only one of the two pairs is there
        "a.yml users[id=7].id 1 services.web.replicas 4",
        // the name is misspelled
        "a.yml users[name=aad].name bob",
        "a.yml users[name=boob].name ada",
        // another value has the new one
        "a.yml users[name=eve].id 2",
        "a.yml services[*].replicas 1 --where services[*].image=redis:7",
    ] {
        let place = shop();
        let arguments: Vec<&str> = ["set"].into_iter().chain(call.split(' ')).collect();
        let ran = place.run(&arguments);
        assert_eq!(ran.code, 2, "{call}: {}", ran.messages);
        assert_eq!(place.all(), shop().all(), "{call}");
    }
}

#[test]
fn a_rename_and_a_move_can_run_twice() {
    for call in [
        "rename a.yml services.web shop",
        "rename a.yml services.web web2",
        "rename a.yml users[name=ada].id number",
        "rename k spec.replicas count",
        "rename k spec.replicas count --where kind=Deployment",
        "rename k spec.replicas count --where spec.replicas=1",
        "rename m.yml spec.replicas count --document Deployment/web",
        "rename m.yml spec.replicas count --where metadata.name=web",
        "move m.yml spec.replicas metadata.replicas --all-documents",
        "move a.yml services.web web",
        "move a.yml services.web.replicas services.db.count",
        "move k/one.yml spec.replicas metadata.replicas --where spec.replicas=1",
    ] {
        let place = shop();
        let arguments: Vec<&str> = call.split(' ').collect();
        place.run(&arguments).says(0, &["changed"]);
        let after = place.all();
        place
            .run(&arguments)
            .says(0, &["this is done already, most likely by the same command"]);
        assert_eq!(place.all(), after, "{call}");
    }
    for call in [
        // both are there
        "rename a.yml services.web db",
        "move a.yml services.web.image services.db.image",
        // none of them
        "rename a.yml services.api shop",
        "move a.yml services.api shop",
        "rename k spec.paused stopped",
        // the old name is misspelled
        "rename a.yml services.wbe db",
        "move a.yml services.web.imag services.db.image",
    ] {
        let place = shop();
        let ran = place.run(&call.split(' ').collect::<Vec<_>>());
        assert_eq!(ran.code, 2, "{call}: {}", ran.messages);
        assert_eq!(place.all(), shop().all(), "{call}");
    }
}
