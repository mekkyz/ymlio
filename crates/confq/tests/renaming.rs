//! `rename`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const COMPOSE: &str = "services:\n  web: # the page\n    image: nginx:1.27\n    container-name: a\n    depends_on: [db]\n\n  # the data\n  \
                       'db':\n    image: postgres:17\n    container-name: b\n";
const APP: &str = "kind: Service\nmetadata: {labels: {app: x}}\n---\nkind: Deployment\nmetadata: {labels: {app: x}}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("twice.yml", "a: 1\nb: 2\na: {c: 3}\n"),
        ("data.yml", "data:\n  config: 1\n"),
        ("k8s/app.yml", APP),
        ("k8s/job.yml", "kind: Job\nspec: {}\n"),
        ("k8s/web.yml", "kind: Service\nmetadata: {labels: {app: y}}\n"),
    ])
}

const NAMES: &str = "services[*].container-name";

#[test]
fn only_the_key_changes() {
    let place = place();
    let call = ["rename", "compose.yml", "services.db", "data"];
    let before = place.all();
    let noted = "note: compose.yml: line 5: db is also at services.web.depends_on[0], nothing changes there\n";
    let shown = place.run(&[&call[..], &["-n"]].concat());
    shown.says(
        0,
        &[
            noted,
            "dry run, nothing was written (1 line changed, 9 stay exactly as they are)\n",
        ],
    );
    assert!(shown.output.contains("-  'db':\n+  'data':\n"), "{}", shown.output);
    assert_eq!(place.all(), before);
    let changed = "changed compose.yml (1 line changed, 9 stay exactly as they are)\n";
    place.run(&call).expect(0, "", &[noted, changed]);
    assert_eq!(place.read("compose.yml"), COMPOSE.replace("'db':", "'data':"));
    place.run(&call).expect(
        0,
        "",
        &["services.data is there already and services.db is not, so nothing changes"],
    );
    let printed = place.run_with("a: 1 # x\n", &["rename", "-", "a", "no"]);
    printed.expect(0, "\"no\": 1 # x\n", &[""]);
}

#[test]
fn every_entry_is_renamed_and_a_second_call_ends_with_0() {
    let place = place();
    let call = ["rename", "compose.yml", NAMES, "container_name"];
    place.run(&call).expect(
        0,
        "",
        &[
            "compose.yml:4   services.web.container-name  renamed to container_name\n\
           compose.yml:10  services.db.container-name   renamed to container_name\n\
           changed compose.yml (2 lines changed, 8 stay exactly as they are)\n",
        ],
    );
    let expected = COMPOSE.replace("container-name", "container_name");
    assert_eq!(place.read("compose.yml"), expected);
    // the new name looks like a correction of the old one
    let place = Workplace::new(&[("a.yml", "s:\n  web: {enviroment: 1}\n  db: {enviroment: 2}\n")]);
    for path in ["s[*].enviroment", "[**].enviroment"] {
        let call = ["rename", "a.yml", path, "environment"];
        let first = place.run(&call);
        assert_eq!(first.code, 0, "{}", first.messages);
        place
            .run(&call)
            .expect(0, "", &["a.yml stays as it is, nothing is different\n"]);
    }
    let other = ["rename", "a.yml", "s[*].enviroment", "env"];
    place.run(&other).expect(2, "", &["but there is s[*].environment"]);
}

#[test]
fn conditions_choose_entries_and_documents() {
    let place = place();
    let call = [
        "rename",
        "compose.yml",
        NAMES,
        "name",
        "--without",
        "services[*].depends_on",
    ];
    place.run(&call).expect(
        0,
        "",
        &["compose.yml:10  services.db.container-name  renamed to name\n"],
    );
    let call = ["rename", "k8s", "metadata.labels.app", "name"];
    place.run(&[&call[..], &["--where", "kind=Service"]].concat()).expect(
        0,
        "",
        &["k8s/app.yml:2  metadata.labels.app  renamed to name\n\
           k8s/web.yml:2  metadata.labels.app  renamed to name\n\
           2 values in 2 files changed, 1 file has no document with kind=Service\n"],
    );
    assert_eq!(place.read("k8s/app.yml"), APP.replacen("app", "name", 1));
    let shown = place.run(&[&call[..], &["-n"]].concat());
    shown.expect(0, "k8s/app.yml:5  metadata.labels.app  renamed to name\n", &[""]);
}

#[test]
fn a_line_names_one_of_two_equal_keys() {
    let place = place();
    place.run(&["rename", "twice.yml", "a", "x"]).expect(
        2,
        "",
        &["tip: confq rename twice.yml:3 x takes the one on line 3\n"],
    );
    place.run(&["rename", "twice.yml:3", "x"]).expect(
        2,
        "",
        &[
            "line 3 has 2 keys: a (column 1), a.c (column 5)",
            "twice.yml:3:1 x takes the first",
        ],
    );
    let changed = "twice.yml:3  a  renamed to x\nchanged twice.yml (1 line changed, 2 stay exactly as they are)\n";
    place.run(&["rename", "twice.yml:3:1", "x"]).expect(0, "", &[changed]);
    assert_eq!(place.read("twice.yml"), "a: 1\nb: 2\nx: {c: 3}\n");
}

#[test]
fn nothing_is_written_if_one_key_cannot_be_renamed() {
    let place = place();
    let before = place.all();
    let calls: &[(&[&str], &[&str])] = &[
        (
            &["compose.yml", "services.db", "web"],
            &["the key web is there already, on line 2"],
        ),
        (
            &["compose.yml", NAMES, "image"],
            &["services.web.container-name cannot be renamed: the key image is there"],
        ),
        (
            &["k8s", "metadata.labels", "metadata"],
            &["2 documents have metadata.labels"],
        ),
        (
            &["k8s", "metadata", "kind", "--all-documents"],
            &["nothing was written, because of 2 files"],
        ),
        (
            &["compose.yml", "services[*]", "x"],
            &["all entries at services[*] would get the same name"],
        ),
        (
            &["compose.yml", "services[*].depends_on[*]", "x"],
            &["would get the same name"],
        ),
        (
            &["compose.yml", "services.web.depends_on[0]", "x"],
            &["services.web.depends_on[0] has no key"],
        ),
        (&["compose.yml", "services.db"], &["NEW-KEY is missing"]),
        (&["compose.yml:2"], &["NEW-KEY is missing"]),
        (&["compose.yml"], &["PATH is missing"]),
        (&["compose.yml", "services.db", ""], &["NEW-KEY is empty"]),
        (
            &["compose.yml", "services.db", "x", "y"],
            &["so \"y\" is one argument too many"],
        ),
        (
            &["compose.yml", "services.db", "\"db\""],
            &["rename does not change the quotes around a key"],
        ),
        (&["compose.yml", "services.db", "\"\""], &["NEW-KEY is empty"]),
        (
            &["compose.yml", "services.db", "-x"],
            &["if -x is the new key, put -- in front of it"],
        ),
        (
            &["compose.yml:2", "services.db", "x"],
            &["compose.yml:2 already names a key, so \"services.db\" is one"],
        ),
        (
            &["compose.yml", "twice.yml", "a", "x"],
            &["twice.yml is a file and not a path"],
        ),
        (
            &["compose.yml", "services.db", "\"x\""],
            &["did you mean confq rename compose.yml services.db x\n"],
        ),
        (
            &["compose.yml", "services.dbb", "x"],
            &["did you mean confq rename compose.yml services.db x\n"],
        ),
        (&["k8s:2", "x"], &["a line leads to a value of one file only"]),
    ];
    for (words, messages) in calls {
        place.run(&[&["rename"], *words].concat()).expect(2, "", messages);
        assert_eq!(place.all(), before, "{words:?}");
    }
}

#[test]
fn an_action_of_a_template_only_counts_in_the_key() {
    let chart = "a: 1\nimage: {{ .y }} # x\n{{- if .x }}\nc: 1\n{{- end }}\nr:\n  {{- toYaml .r | nindent 2 }}\n{{ .k }}-name: 2\n";
    let place = Workplace::new(&[("chart.yml", chart)]);
    for (old, new) in [("image", "picture"), ("c", "d"), ("r", "resources")] {
        place
            .run(&["rename", "chart.yml", old, new])
            .says(0, &["1 line changed"]);
    }
    let expected = chart
        .replace("image:", "picture:")
        .replace("c: 1", "d: 1")
        .replace("r:\n", "resources:\n");
    assert_eq!(place.read("chart.yml"), expected);
    let refused = [
        (
            "chart.yml:8",
            "x",
            "only the template decides the name of \"{{ .k }}-name\"",
        ),
        (
            "chart.yml:1",
            "{{ x }}",
            "the new key has {{ in it, which would start a new template action",
        ),
    ];
    for (line, name, message) in refused {
        place.run(&["rename", line, name]).expect(2, "", &[message]);
    }
    assert_eq!(place.read("chart.yml"), expected);
}

#[test]
fn a_whole_path_is_no_new_name() {
    let place = place();
    let whole: &[(&str, &str, &str, &str)] = &[
        ("compose.yml", "services.db", "services.data", "services.db data"),
        ("compose.yml", "/services/db", "/services/data", "/services/db data"),
        (
            "compose.yml",
            NAMES,
            "services[*].name",
            "'services[*].container-name' name",
        ),
        (
            "compose.yml",
            NAMES,
            "services.web.name",
            "'services[*].container-name' name",
        ),
        ("data.yml", "data.config", "data.json", "data.config json"),
        ("data.yml", ".data.config", ".data.json", "data.config json"),
        ("data.yml", "data.config", ".data.json", "data.config json"),
        ("data.yml", "data[\"config\"]", "data[\"json\"]", "data.config json"),
        ("data.yml", "data.config", "data.-x", "data.config -- -x"),
        ("data.yml", "data.config", "data.config", "data.config config"),
    ];
    for (file, path, name, right) in whole {
        let tip = format!("did you mean confq rename {file} {right}\n");
        place
            .run(&["rename", file, path, name])
            .expect(2, "", &[&tip, "and not a path such as"]);
    }
    let tip = "if the dot is a part of the name: confq rename data.yml:LINE data.json\n";
    place
        .run(&["rename", "data.yml", "data.config", "data.json"])
        .says(2, &[tip]);
    place
        .run(&["rename", "data.yml:2", "data.json"])
        .says(0, &["renamed to data.json\n"]);
    assert_eq!(place.read("data.yml"), "data:\n  data.json: 1\n");
    // the key of a ConfigMap is often the name of a file beside it
    place
        .run(&["rename", "data.yml:2", "twice.yml"])
        .says(0, &["renamed to twice.yml\n"]);
    for (path, name) in [
        ("services.db", "a.b"),
        ("services.db", "/services/x"),
        ("[**].image", "a.b"),
    ] {
        assert_eq!(
            place.run(&["rename", "compose.yml", path, name, "-n"]).code,
            0,
            "{name}"
        );
    }
}

#[test]
fn many_files_get_only_a_few_notes() {
    let names: Vec<String> = (1..=8).map(|number| format!("many/{number}.yml")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "a: 1\nneeds: a\n")).collect();
    let ran = Workplace::new(&files).run(&["rename", "many", "a", "z", "-n"]);
    ran.says(0, &["note: 3 more files with the old name in other places\n"]);
    assert_eq!(
        ran.messages.matches("a is also at needs").count(),
        5,
        "{}",
        ran.messages
    );
}

/// Whoever reads that `web` is also at `password` knows the password.
#[test]
fn no_note_about_an_old_name_tells_what_a_value_is() {
    let yaml = "services:\n  web: {}\n  db:\n    depends_on: [web]\n    user: web\n    command: [web]\nnets: {web: {name: web}}\npassword: web\n";
    let json = "{\n  \"web\": 1,\n  \"needs\": [\"web\"],\n  \"password\": \"web\"\n}\n";
    let toml = "password = \"web\"\n[dependencies]\nweb = \"1\"\n[features]\nall = [\"web\"]\n[db]\nusers = [\"web\"]\n[bin]\nname = \"web\"\n";
    let place = Workplace::new(&[("a.yml", yaml), ("a.json", json), ("a.toml", toml)]);
    for (file, path, expected) in [
        (
            "a.yml",
            "services.web",
            "web is also at services.db.depends_on[0], nets.web, nets.web.name, nothing",
        ),
        ("a.json", "web", "web is also at needs[0], nothing"),
        (
            "a.toml",
            "dependencies.web",
            "web is also at features.all[0], bin.name, nothing",
        ),
    ] {
        let run = place.run(&["rename", file, path, "front"]);
        run.says(0, &[expected]);
    }
}

#[test]
fn a_key_that_is_there_twice_is_not_renamed_already() {
    let text = "c: {q: 1, q: 2, z: 3}\n";
    let place = Workplace::new(&[("k/a.yml", text)]);
    for call in [["rename", "c.q", "z"], ["move", "c.q", "c.z"]] {
        let [command, old, new] = call;
        for file in ["k", "k/a.yml"] {
            let ran = place.run(&[command, file, old, new]);
            ran.says(2, &["the key c.q appears twice"]);
            assert!(!ran.messages.contains("already"), "{}", ran.messages);
        }
    }
    assert_eq!(place.read("k/a.yml"), text);
}
