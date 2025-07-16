//! Paths with `[*]` and `[**]`, and conditions with `--where` and `--without`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const COMPOSE: &str = "services:\n  web:\n    image: nginx:1.27\n    restart: unless-stopped\n    ports: [\"80:80\"]\n  \
                       worker:\n    build: . # no image\n    command: |\n      one\n      two\n  db:\n    \
                       image: postgres:17\n    restart: \"no\"\n    build:\n      context: db\n";
const BACKUP: &str = "kind: CronJob\nmetadata:\n  name: backup\nspec:\n  jobTemplate:\n    spec:\n      containers:\n        \
                      - name: backup\n          image: nginx:1.27\n";
const SHOP: &str = "kind: Deployment\nmetadata:\n  name: web\nspec:\n  initContainers:\n    - {name: wait, image: busybox}\n  \
                    containers:\n    - name: web\n      image: nginx:1.27\n    - name: log\n      image: fluent\n---\nkind: Service\nmetadata:\n  \
                    name: web\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("empty.yml", "services:\n"),
        ("k8s/backup.yml", BACKUP),
        ("k8s/shop.yml", SHOP),
        ("k8s/README.md", "image: none\n"),
    ])
}

#[test]
fn every_entry_gives_one_line() {
    let place = place();
    for (arguments, expected) in [
        (
            vec!["get", "compose.yml", "services[*].image"],
            "nginx:1.27\npostgres:17\n",
        ),
        (vec!["get", "compose.yml", "services[*].build.context"], "db\n"),
        (vec!["get", "compose.yml", "services.web.ports[*]"], "80:80\n"),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--without",
                "services[*].restart",
            ],
            "services.worker\n",
        ),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--where",
                "services[*].restart=no",
            ],
            "services.db\n",
        ),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--without",
                "services[*].restart=no",
            ],
            "services.web\nservices.worker\n",
        ),
        (
            vec![
                "get",
                "compose.yml",
                "[**].image",
                "--without",
                "[**].restart=no",
                "--where",
                "[**].image=nginx:1.27",
            ],
            "nginx:1.27\n",
        ),
        (
            vec!["get", "--path", "compose.yml", "[**].restart"],
            "services.web.restart\nservices.db.restart\n",
        ),
        (
            vec!["paths", "compose.yml", "services[*].build"],
            "services.worker.build\t.\nservices.db.build.context\tdb\n",
        ),
    ] {
        place.run(&arguments).expect(0, expected, &[]);
    }
    place
        .run_with(COMPOSE, &["get", "-", "[**].context"])
        .expect(0, "db\n", &[]);
}

#[test]
fn a_question_that_finds_nothing_is_no_error() {
    let place = place();
    for (arguments, note) in [
        (
            vec!["get", "compose.yml", "services[*].labels"],
            "note: compose.yml: nothing found, 3 entries looked at\n",
        ),
        (
            vec!["get", "compose.yml", "services[*].imaaage"],
            "note: compose.yml: nothing found, 3 entries looked at, close to it is services[*].image\n",
        ),
        (
            vec![
                "paths",
                "compose.yml",
                "services[*]",
                "--where",
                "services[*].restart=never",
            ],
            "note: compose.yml: nothing found, 3 entries looked at, \
             ymlio get compose.yml 'services[*].restart' shows the values\n",
        ),
        (
            vec![
                "get",
                "compose.yml",
                "services.web.image",
                "--where",
                "services[*].restart=never",
            ],
            "note: compose.yml: nothing found, 1 document looked at, \
             ymlio get compose.yml 'services[*].restart' shows the values\n",
        ),
        (
            vec!["get", "empty.yml", "services[*].image"],
            "note: empty.yml: nothing found, services has no entries\n",
        ),
        (
            vec!["get", "empty.yml", "[**].image"],
            "note: empty.yml: nothing found\n",
        ),
        (vec!["get", "k8s", "[**].nothing"], "note: nothing found in 2 files\n"),
        (
            vec!["get", "k8s", "metadata.name", "--where", "kind=Pod"],
            "note: nothing found in 2 files\n",
        ),
        (
            vec!["get", "k8s", "spec[*].replicas"],
            "note: nothing found in 2 files\n",
        ),
    ] {
        place.run(&arguments).expect(0, "", &[note]);
    }
}

#[test]
fn a_misspelled_key_is_an_error() {
    let place = place();
    for (arguments, message, tip) in [
        (
            vec!["get", "compose.yml", "services[*].restrat"],
            "error: compose.yml: nothing here has services[*].restrat, but there is services[*].restart\n",
            "did you mean ymlio get compose.yml 'services[*].restart'\n",
        ),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--without",
                "services[*].restrat",
            ],
            "error: compose.yml: nothing here has services[*].restrat, but there is services[*].restart\n",
            "did you mean ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'\n",
        ),
        (
            vec!["get", "--path", "compose.yml", "services[*]", "--where", "restart=no"],
            "error: compose.yml: nothing here has restart, but there is services[*].restart\n",
            "did you mean ymlio get --path compose.yml 'services[*]' --where 'services[*].restart=no'\n",
        ),
        (
            vec!["paths", "k8s", "[**].imgae"],
            "error: k8s: nothing here has [**].imgae, but there is [**].image\n",
            "did you mean ymlio paths k8s '[**].image'\n",
        ),
        (
            vec!["get", "k8s", "metadata.name", "--where=knid=Service"],
            "error: k8s: nothing here has knid, but there is kind\n",
            "did you mean ymlio get k8s metadata.name --where=kind=Service\n",
        ),
        (
            vec!["get", "compose.yml", "services[*].port"],
            "error: compose.yml: nothing here has services[*].port, but there is services[*].ports\n",
            "did you mean ymlio get compose.yml 'services[*].ports'\n",
        ),
        (
            vec!["get", "k8s", "[**].container[*].name"],
            "error: k8s: nothing here has [**].container[*].name, but there is [**].containers[*].name\n",
            "did you mean ymlio get k8s '[**].containers[*].name'\n",
        ),
        (
            vec!["get", "compose.yml", "service[*].image"],
            "error: compose.yml: there is nothing at service: the keys are services\n",
            "did you mean ymlio get compose.yml 'services[*].image'\n",
        ),
        (
            vec!["get", "k8s/shop.yml", "sepc[*].x"],
            "error: k8s/shop.yml: none of the 2 documents has this path, document 1: there is nothing at sepc",
            "did you mean ymlio get k8s/shop.yml 'spec[*].x'\n",
        ),
        (
            vec!["get", "k8s", "service[*].image"],
            "error: none of the 2 files has service\n",
            "",
        ),
        (
            vec!["get", "k8s", "spec.container"],
            "error: k8s: nothing here has spec.container, but there is spec.containers\n",
            "did you mean ymlio get k8s spec.containers\n",
        ),
        (
            vec!["get", "compose.yml", "services.web.image[*]"],
            "error: compose.yml: services.web.image is a single value, so it has no entries (line 3)\n",
            "",
        ),
    ] {
        place.run(&arguments).expect(2, "", &[message, tip]);
    }
}

#[test]
fn a_condition_without_a_value_asks_for_the_key() {
    let place = place();
    for (arguments, expected) in [
        (
            vec!["compose.yml", "services[*]", "--where", "services[*].restart"],
            "services.web\nservices.db\n",
        ),
        (
            vec![
                "compose.yml",
                "services[*]",
                "--where",
                "services[*].image",
                "--without",
                "services[*].ports",
            ],
            "services.db\n",
        ),
        (
            vec!["k8s", "kind", "--where", "spec.jobTemplate"],
            "k8s/backup.yml:1\tkind\n",
        ),
        (vec!["k8s", "kind", "--where", "spec.nothing"], ""),
    ] {
        place
            .run(&[&["get", "--path"], &arguments[..]].concat())
            .expect(0, expected, &[]);
    }
    place
        .run(&[
            "set",
            "compose.yml",
            "services[*].init",
            "true",
            "--where",
            "services[*].build",
        ])
        .says(0, &["changed compose.yml (2 lines added"]);
    place
        .run(&["delete", "k8s", "spec", "--where", "metadata.labels"])
        .says(2, &["none of the 2 files has a document with metadata.labels"]);
}

#[test]
fn operators_of_other_programs_are_no_conditions() {
    let place = place();
    place.write("odd.yml", "a!: 1\nb: =2\n\"c>\": 3\n");
    let before = place.all();
    for (flag, condition, operator, right) in [
        (
            "--where",
            "services[*].restart!=always",
            "!=",
            "--without 'services[*].restart=always'",
        ),
        (
            "--without",
            "services[*].restart!=no",
            "!=",
            "--where 'services[*].restart=no'",
        ),
        (
            "--where",
            "services[*].restart==no",
            "==",
            "--where 'services[*].restart=no'",
        ),
        (
            "--without",
            "services[*].restart == no",
            "==",
            "--without 'services[*].restart=no'",
        ),
        (
            "--where",
            "services[*].cpus>=2",
            ">=",
            "https://github.com/mikefarah/yq can do this",
        ),
        (
            "--where",
            "services[*].cpus<2",
            "<",
            "https://github.com/mikefarah/yq can do this",
        ),
    ] {
        let message = format!("{flag} compares with = and knows no {operator}\n");
        for command in ["get", "paths", "set", "delete"] {
            for file in ["compose.yml", "."] {
                let mut arguments = vec![command, file, "services[*].image"];
                if command == "set" {
                    arguments.push("x");
                }
                for ran in [
                    place.run(&[&arguments[..], &[flag, condition]].concat()),
                    place.run(&[&arguments[..], &[&format!("{flag}={condition}")]].concat()),
                ] {
                    ran.expect(2, "", &[&message, &format!("{right}\n")]);
                }
            }
        }
    }
    for (condition, expected) in [("a!=1", "1\n"), ("b==2", "1\n"), ("c>=3", "1\n"), ("c>", "1\n")] {
        place
            .run(&["get", "odd.yml", "a!", "--where", condition])
            .expect(0, expected, &[]);
    }
    assert_eq!(place.all(), before);
}

#[test]
fn a_question_with_two_meanings_is_refused() {
    let place = place();
    let before = place.all();
    for (arguments, message, tip) in [
        (
            vec![
                "get",
                "compose.yml",
                "services[*].image",
                "--where",
                "[**].image=nginx:1.27",
            ],
            "error: --where [**].image=nginx:1.27 and the path services[*].image do not start with the same [*]\n",
            "such as --where 'services[*].image=nginx:1.27'\n",
        ),
        (
            vec!["paths", "compose.yml", "services[*].image", "--without", "[**].restart"],
            "error: --without [**].restart and the path services[*].image do not start with the same [*]\n",
            "such as --without 'services[*].restart'\n",
        ),
        (
            vec!["get", "compose.yml", "[**]"],
            "error: the path [**] needs a key behind [**]\n",
            "[**].image finds every image, however deep\n",
        ),
        (
            vec!["paths", "compose.yml", "[**]"],
            "error: the path [**] needs a key behind [**]\n",
            "",
        ),
        (
            vec!["get", "compose.yml", "services[*]", "--where", "=x"],
            "error: --where needs a path, such as kind=Deployment or spec.replicas, not \"=x\"\n",
            "",
        ),
        (
            vec!["get", "compose.yml:3", "--where", "a=b"],
            "error: a line is one value already, so --where and --without need a path\n",
            "",
        ),
        (
            vec!["get", "k8s", "[**].image", "--document", "2"],
            "error: --document is for one file, use --where for several\n",
            "",
        ),
        (
            vec!["get", "k8s/shop.yml", "kind", "--document", "2", "--without", "a"],
            "error: use --document or --without, not both\n",
            "",
        ),
        (vec!["get", "k8s"], "error: PATH is missing\n", ""),
    ] {
        place.run(&arguments).expect(2, "", &[message, tip]);
    }
    for (arguments, name) in [
        (vec!["edit", "compose.yml", "services[*]"], "edit"),
        (vec!["log", "compose.yml", "services[*]"], "log"),
        (vec!["why", "compose.yml", "services[*]"], "why"),
        (vec!["split", "compose.yml", "--at", "services[*]"], "split"),
    ] {
        place.run(&arguments).expect(
            2,
            "",
            &[
                &format!("error: compose.yml: services[*] means several values, and {name} needs one\n"),
                "ymlio get --path compose.yml 'services[*]' lists them\n",
            ],
        );
    }
    assert_eq!(place.all(), before);
}

#[test]
fn get_stops_at_everything_that_needs_several_lines() {
    let place = place();
    for (path, message) in [
        ("services[*]", "services.web is a map"),
        ("services[*].ports", "services.web.ports is a list"),
        ("services[*].command", "services.worker.command has several lines"),
    ] {
        place.run(&["get", "compose.yml", path, "--without", "a"]).expect(
            2,
            "",
            &[
                &format!("error: compose.yml: {message}, and get prints one line for each value\n"),
                &format!("ymlio get --path compose.yml '{path}' --without a shows where they are\n"),
                &format!("ymlio paths compose.yml '{path}' --without a lists what is in them\n"),
            ],
        );
    }
    place.run(&["get", "k8s", "metadata"]).expect(
        2,
        "",
        &["error: k8s/backup.yml: metadata is a map, and get prints one line for each value\n"],
    );
    place.write("line.yml", "a: |\n  one\nb: \"x\\ry\"\nc:\nd: ''\n");
    place.run(&["get", "line.yml", "[**].a"]).expect(0, "one\n", &[]);
    place
        .run(&["get", "line.yml", "[*]"])
        .expect(2, "", &["error: line.yml: b has several lines"]);
    place.run(&["get", "line.yml", "[**].c"]).expect(0, "\n", &[]);
}

#[test]
fn get_leaves_out_maps_and_lists_between_single_values() {
    let place = place();
    place.write(
        "chart/values.yaml",
        "image: {name: shop, tag: 1}\nweb: {image: nginx}\nlog: {image: [a]}\nold: {image: {tag: 2}}\n",
    );
    let maps = "note: 2 maps and 1 list are left out, ymlio paths chart '[**].image' lists what is in them\n";
    place.run(&["get", "chart", "[**].image"]).expect(0, "nginx\n", &[maps]);
    place.run(&["get", "compose.yml", "services[*].build"]).expect(
        0,
        ".\n",
        &["note: 1 map is left out, ymlio paths compose.yml 'services[*].build' lists what is in it\n"],
    );
    place.write("chart/broken.yaml", "a: [1\n");
    place.run(&["get", "chart", "log.image"]).expect(
        2,
        "",
        &[
            "error: chart/values.yaml: log.image is a list, and get prints one line for each value\n",
            "error: chart/broken.yaml:1: the [ that opens here is never closed",
        ],
    );
    let path = ["get", "--path", "chart/values.yaml", "[**].image"];
    let ran = place.run(&path);
    ran.expect(0, "image\nweb.image\nlog.image\nold.image\n", &[]);
    assert_eq!(ran.messages, "");
}

#[test]
fn a_folder_answers_for_all_its_files() {
    let place = place();
    let paths = "k8s/backup.yml:9\tspec.jobTemplate.spec.containers[0].image\nk8s/shop.yml:6:20\tspec.initContainers[0].image\n\
                 k8s/shop.yml:9\tspec.containers[0].image\nk8s/shop.yml:11\tspec.containers[1].image\n";
    for word in ["k8s", "k8s/", "k8s/*.yml"] {
        place
            .run(&["get", word, "[**].image"])
            .expect(0, "nginx:1.27\nbusybox\nnginx:1.27\nfluent\n", &[]);
        place.run(&["get", "--path", word, "[**].image"]).expect(0, paths, &[]);
    }
    for (arguments, expected) in [
        (
            vec![
                "paths",
                "k8s",
                "[**].containers[*].name",
                "--where",
                "[**].containers[*].image=nginx:1.27",
            ],
            "k8s/backup.yml:8\tspec.jobTemplate.spec.containers[0].name\tbackup\nk8s/shop.yml:8\tspec.containers[0].name\tweb\n",
        ),
        (
            vec!["get", "k8s", "metadata.name", "--where", "[**].image=nginx:1.27"],
            "backup\nweb\n",
        ),
        (vec!["get", "k8s", "kind"], "CronJob\nDeployment\nService\n"),
        (
            vec!["paths", "k8s", "--where", "kind=Service"],
            "k8s/shop.yml:13\tkind\tService\nk8s/shop.yml:15\tmetadata.name\tweb\n",
        ),
    ] {
        place.run(&arguments).expect(0, expected, &[]);
    }
    place.write(
        "k8s/chart.yml",
        "a: {{ .Values.a }}\n{{- if .Values.b }}\nimage: x\n{{- end }}\n",
    );
    place.write("k8s/only-comments.yml", "# nothing\n");
    place.run(&["get", "k8s", "kind"]).expect(
        0,
        "CronJob\nDeployment\nService\n",
        &["note: k8s/chart.yml is a template and is left out\n"],
    );
    // this one is not even readable as a template
    place.write(
        "charts/hpa.yml",
        "a: x/{{ if .x -}}\nv2\n{{- else -}}\nv1\n{{- end }}\n",
    );
    place.write("charts/web.yml", "a: 1\n");
    let note = "note: charts/hpa.yml is a template and is left out\n";
    place.run(&["get", "charts", "a"]).expect(0, "1\n", &[note]);
    place
        .run(&["paths", "charts", "[**].a"])
        .expect(0, "charts/web.yml:1\ta\t1\n", &[note]);
    place
        .run(&["get", "charts/hpa.yml", "a"])
        .expect(2, "", &["charts/hpa.yml:2: this template cannot be read"]);
    place.write("k8s/broken.yml", "a: [1\n");
    place.run(&["get", "k8s", "kind"]).expect(
        2,
        "CronJob\nDeployment\nService\n",
        &[
            "note: k8s/chart.yml is a template and is left out\n",
            "error: k8s/broken.yml:1: the [ that opens here is never closed",
        ],
    );
    let all = place.run(&["paths", "k8s"]);
    assert_eq!((all.code, all.output.lines().count()), (2, 14), "{}", all.output);
    place.write("none/a.txt", "a: 1\n");
    place
        .run(&["get", "none", "a"])
        .expect(2, "", &["error: there are no .yml or .yaml files in none\n"]);
}

#[test]
fn a_path_for_yq_gets_the_one_for_ymlio() {
    let place = place();
    place.write("dot.yml", ".hidden: {script: x}\nbuild: {extends: .hidden}\n");
    let before = place.all();
    for (arguments, message, tips) in [
        (
            vec!["get", "compose.yml", ".services[].image"],
            "the path .services[].image is written as for yq",
            vec!["did you mean ymlio get compose.yml 'services[*].image'"],
        ),
        (
            vec!["get", "compose.yml", "$..image"],
            "the path $..image is written as for JSONPath",
            vec!["did you mean ymlio get compose.yml '[**].image'"],
        ),
        (
            vec!["get", "compose.yml", "$.services[*].image"],
            "compose.yml: there is nothing at $: the keys are services",
            vec!["did you mean ymlio get compose.yml 'services[*].image'"],
        ),
        (
            vec!["set", "compose.yml", ".services[].restart", "always"],
            "the path .services[].restart is written as for yq",
            vec!["did you mean ymlio set compose.yml 'services[*].restart' always"],
        ),
        (
            vec!["set", "compose.yml", ".services.db.image = \"x\""],
            "VALUE is missing",
            vec!["did you mean ymlio set compose.yml services.db.image x"],
        ),
        (
            vec!["set", "compose.yml", "services.*.restart", "always"],
            "compose.yml: there is nothing at services.*: the keys are web, worker, db",
            vec!["every entry is [*]: ymlio set compose.yml 'services[*].restart' always"],
        ),
        (
            vec!["get", "k8s", "spec.*.image"],
            "none of the 2 files has spec.*.image",
            vec!["every entry is [*]: ymlio get k8s 'spec[*].image'"],
        ),
        (
            vec!["delete", "k8s", "spec.*.image"],
            "none of the 2 files has spec.*.image",
            vec!["every entry is [*]: ymlio delete k8s 'spec[*].image'"],
        ),
        (
            vec!["get", "k8s", ".metadata.name"],
            "the path .metadata.name is written as for yq",
            vec![
                "did you mean ymlio get k8s metadata.name",
                "put a key that starts with a dot in double quotes",
            ],
        ),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--where",
                ".services[].restart=no",
            ],
            "the path .services[].restart is written as for yq",
            vec!["did you mean ymlio get --path compose.yml 'services[*]' --where 'services[*].restart=no'"],
        ),
        (
            vec![
                "get",
                "--path",
                "compose.yml",
                "services[*]",
                "--without",
                "services.*.restart",
            ],
            "compose.yml: nothing here has services.*.restart, but there is services[*].restart",
            vec!["did you mean ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'"],
        ),
        (
            vec!["get", "dot.yml", ".hidden.script"],
            "the path .hidden.script must not start with a dot",
            vec!["did you mean ymlio get dot.yml '\".hidden\".script'"],
        ),
        (
            vec!["get", "dot.yml", ".build.extends"],
            "the path .build.extends is written as for yq",
            vec!["did you mean ymlio get dot.yml build.extends"],
        ),
        (
            vec!["get", "compose.yml", "."],
            "the path . is written as for yq",
            vec!["did you mean ymlio get compose.yml ''"],
        ),
        (
            vec!["get", "compose.yml", "services.web.ports[-1]"],
            "the path services.web.ports[-1] needs a number such as [0] in place of [-1]",
            vec![
                "items count from the first one, which is [0], and ymlio get --path compose.yml 'services.web.ports[*]' lists them",
            ],
        ),
    ] {
        let ran = place.run(&arguments);
        ran.expect(2, "", &[&format!("error: {message}")]);
        let found: Vec<_> = ran
            .messages
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("tip: "))
            .collect();
        assert_eq!(found, tips, "{arguments:?}");
    }
    for arguments in [
        vec!["get", "compose.yml", ".services | keys"],
        vec!["get", "compose.yml", ".services[] | select(.restart == null)"],
        vec!["get", "compose.yml", "services.web.x // 1"],
        vec!["get", "k8s", "kind | length"],
        vec!["set", "k8s", "kind | length", "x"],
        vec!["delete", "compose.yml", "services[?(@.image)]"],
    ] {
        place.run(&arguments).expect(
            2,
            "",
            &[
                "error: ymlio has paths, but no language like the one of yq\n",
                "tip: for entries that have a key or a value, or do not, see --where and --without in 'ymlio get --help'\n",
                "tip: https://github.com/mikefarah/yq can do this\n",
            ],
        );
    }
    assert_eq!(place.all(), before);
}

#[test]
fn a_pattern_without_quotes_is_explained() {
    let place = place();
    let tip = |command: &str| format!("put a pattern for several files in quotes: ymlio {command} '*.yml' PATH …\n");
    for command in ["get", "paths"] {
        for arguments in [
            vec![command, "k8s/backup.yml", "k8s/shop.yml", "[**].image"],
            vec![command, "k8s/backup.yml", "k8s/shop.yml"],
            vec![command, "compose.yml", "empty.yml", "k8s/shop.yml", "[**].image"],
        ] {
            let message = format!("error: {} is a file and not a path\n", arguments[2]);
            place.run(&arguments).expect(2, "", &[&message, &tip(command)]);
        }
    }
    place
        .run(&["get", "compose.yml", "services", "web"])
        .expect(2, "", &["error: \"web\" is one argument too many\n"]);
    // a path can look like the name of a file
    place.write("a.yml", "a: {yml: 1}\n");
    place.write("b.yml", "a: {yml: 1}\n");
    place.run(&["get", "b.yml", "a.yml"]).expect(0, "1\n", &[]);
}

#[test]
fn wrong_flags_and_stars_get_a_tip_that_helps() {
    let place = place();
    let ask = ["get", "--path", "compose.yml", "services[*]"];
    place
        .run(&[&ask[..], &["--with", "services[*].image"]].concat())
        .expect(
            2,
            "",
            &["did you mean ymlio get --path compose.yml 'services[*]' --without 'services[*].image'\n"],
        );
    for path in ["services[***].image", "services[ * ].image"] {
        place
            .run(&["get", "compose.yml", path])
            .expect(2, "", &["[*] is every entry, and [**] is any depth\n"]);
    }
}

#[test]
fn each_line_is_listed_once() {
    let place = Workplace::new(&[("a.yml", "labels:\n  labels: {x: 1}\n  y: 2\n")]);
    place
        .run(&["paths", "a.yml", "[**].labels"])
        .expect(0, "labels.labels.x\t1\nlabels.y\t2\n", &[]);
    place
        .run(&["get", "--path", "a.yml", "[**].labels"])
        .expect(0, "labels\nlabels.labels\n", &[]);
}

#[test]
fn documents_have_a_name_that_leads_to_them() {
    let twins = format!("{SHOP}---\nkind: service\nmetadata:\n  name: web\n---\na: 1\n");
    let place = Workplace::new(&[("shop.yml", SHOP), ("twins.yml", &twins)]);
    place
        .run(&["get", "--path", "shop.yml", "metadata.name", "--without", "nothing"])
        .expect(0, "metadata.name\tDeployment/web\nmetadata.name\tService/web\n", &[]);
    place
        .run(&["get", "shop.yml", "metadata", "--where", "kind=Service"])
        .expect(0, "name: web\n", &[]);
    place
        .run(&["get", "shop.yml", "[**].name", "--document", "Service/web"])
        .expect(0, "web\n", &[]);
    place.run(&["paths", "twins.yml", "[*].name"]).expect(
        0,
        "metadata.name\tweb\tDeployment/web\nmetadata.name\tweb\t2\nmetadata.name\tweb\t3\n",
        &[],
    );
    let all = place.run(&["paths", "twins.yml"]).output;
    assert!(
        all.ends_with("\nkind\tservice\t3\nmetadata.name\tweb\t3\na\t1\t4\n"),
        "{all}"
    );
}

#[test]
fn printed_paths_lead_to_the_same_values() {
    let odd = "\"a.b\": {\"c d\": 1}\nx: &x [1, {y: 2}]\nz: *x\nm: {<<: {y: 3}, n: 4}\n---\n\"/a\": {y: \"5\"}\n";
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("k/odd.yml", odd), ("k/shop.yml", SHOP)]);
    let (mut count, mut singles) = (0, 0);
    for (file, path) in [
        ("compose.yml", "[*][*].image"),
        ("compose.yml", "[**].restart"),
        ("k/odd.yml", "[*][*]"),
        ("k/odd.yml", "[*][*].y"),
        ("k/shop.yml", "[**].image"),
        ("k/shop.yml", "[**].name"),
    ] {
        let values = place.run(&["paths", file, path]).output;
        let paths = place.run(&["get", "--path", file, path]).output;
        for line in paths.lines() {
            let (path, document) = line.split_once('\t').unwrap_or((line, "1"));
            let one = place.run(&["get", file, path, "--document", document]);
            assert_eq!(one.code, 0, "{line}: {}", one.messages);
            // maps and lists have a line for each value in them
            let row = values
                .lines()
                .find_map(|row| row.strip_prefix(path)?.strip_prefix('\t'));
            let value = row.map(|row| row.split('\t').next().unwrap_or_default());
            assert!(
                value.is_none_or(|value| value == one.output.trim_end()),
                "{line} in\n{values}"
            );
            singles += usize::from(value.is_some());
            count += 1;
        }
    }
    let values = place.run(&["get", "k", "[**].name"]).output;
    let paths = place.run(&["get", "--path", "k", "[**].name"]).output;
    for (value, line) in values.lines().zip(paths.lines()) {
        let (place_of_value, _) = line.split_once('\t').unwrap();
        place
            .run(&["get", place_of_value])
            .expect(0, &format!("{value}\n"), &[]);
        count += 1;
    }
    assert_eq!((count, singles), (27, 20));
}

#[test]
fn printed_lines_lead_back_to_the_printed_path() {
    let forms = "services:\n  web:\n    build:\n      context: a\n  short: {image: x}\n  tag: !x &y\n    image: x\n  long:\n\n    \
                 # above\n    image: x\nlist:\n  - name: a\n    env: {A: 1, B: 2}\n  -\n    name: b\n  - # none\n    name: c\n  - - 1\n    \
                 - {x: 1}\n  - &z\n    name: d\n  - {name: e}\nflow: [{a: 1}, {b: 2}, [3], {}]\n---\n? list\n: - ? name\n    : \u{e4}\n";
    let place = Workplace::new(&[("k/compose.yml", COMPOSE), ("k/forms.yml", forms), ("k/shop.yml", SHOP)]);
    let mut count = 0;
    for path in [
        "[*]",
        "[*][*]",
        "[*][*][*]",
        "[**].build",
        "[**].containers",
        "[**].containers[*]",
    ] {
        for line in place.run(&["get", "--path", "k", path]).output.lines() {
            let (place_of_value, path) = line.split_once('\t').unwrap();
            let one = place.run(&["get", "--path", place_of_value]);
            assert_eq!((one.code, one.output.trim_end()), (0, path), "{line}: {}", one.messages);
            count += 1;
        }
    }
    assert_eq!(count, 65);
    place.run(&["get", "--path", "k", "services[*]"]).expect(
        0,
        "k/compose.yml:2\tservices.web\nk/compose.yml:6\tservices.worker\nk/compose.yml:11\tservices.db\n\
         k/forms.yml:2\tservices.web\nk/forms.yml:5:3\tservices.short\nk/forms.yml:6\tservices.tag\nk/forms.yml:8\tservices.long\n",
        &[],
    );
}

/// Small files that are always the same.
fn random_services(number: &mut u64) -> String {
    let mut below = |limit: u64| {
        *number = number.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (*number >> 33) % limit
    };
    let mut text = "services:\n".to_string();
    for service in 0..below(7) {
        text += &format!("  s{service}:{}\n", if below(5) == 0 { " {}" } else { "" });
        if !text.ends_with("{}\n") {
            for key in ["restart", "image", "build"] {
                match below(6) {
                    0 => {}
                    1 => text += &format!("    {key}: {{x: always}}\n"),
                    2 => text += &format!("    {key}: \"always\"\n"),
                    3 => text += &format!("    {key}: no\n"),
                    4 => text += &format!("    {key}:\n"),
                    _ => text += &format!("    {key}: always\n"),
                }
            }
        }
    }
    text
}

#[test]
fn where_and_without_share_all_entries() {
    let mut number = 11;
    let place = Workplace::new(&[]);
    for _ in 0..40 {
        let text = random_services(&mut number);
        place.write("a.yml", &text);
        for path in ["services[*]", "[**].restart"] {
            let condition = path.replace("[*]", "[*].restart") + "=always";
            let ask = |flags: &[&str]| place.run(&[&["get", "--path", "a.yml", path], flags].concat());
            let all = ask(&[]);
            let (with, without) = (ask(&["--where", &condition]), ask(&["--without", &condition]));
            assert_eq!([all.code, with.code, without.code], [0, 0, 0], "{text}");
            let mut both: Vec<&str> = with.output.lines().chain(without.output.lines()).collect();
            let mut all: Vec<&str> = all.output.lines().collect();
            both.sort_unstable();
            all.sort_unstable();
            assert_eq!(both, all, "{path} in\n{text}");
            let expected = text
                .lines()
                .filter(|line| line.contains("    restart: ") && line.contains("always"));
            let expected = expected.filter(|line| !line.contains("{x")).count();
            assert_eq!(with.output.lines().count(), expected, "{path} in\n{text}");
        }
    }
}

const RULES: &str = "rules:\n  - {alert: A, for: 5m}\n  - {alert: B}\n  - {record: c}\n  - alert: D\n    for:\n  - {alert: E, for: null}\n  \
                     - {alert: F, for: \"\"}\n  - {record: g, for: ~}\n";

#[test]
fn a_key_with_nothing_behind_it_is_there_and_a_note_counts_it() {
    let documents =
        "kind: A\nspec: {x: 1, replicas: }\n---\nkind: A\nspec: {x: 2}\n---\nkind: B\nspec: {x: 3, replicas: }\n";
    let place = Workplace::new(&[
        ("r.yml", RULES),
        ("k/a.yml", RULES),
        ("k/b.yml", RULES),
        ("d.yml", documents),
    ]);
    let alert = ["rules[*].alert", "--without", "rules[*].for"];
    let empty = "have null or nothing behind rules[*].for, so --without leaves them out\n";
    for (command, file, output, note) in [
        ("get", "r.yml", "B\n", format!("note: r.yml: 2 entries {empty}")),
        (
            "paths",
            "r.yml",
            "rules[1].alert\tB\n",
            format!("note: r.yml: 2 entries {empty}"),
        ),
        ("get", "k", "B\nB\n", format!("note: k: 4 entries {empty}")),
    ] {
        place
            .run(&[&[command, file], &alert[..]].concat())
            .expect(0, output, &[&note]);
    }
    let any_depth = ["get", "r.yml", "[**].alert", "--without", "[**].for"];
    place
        .run(&any_depth)
        .expect(0, "B\n", &["r.yml: 2 entries have null or nothing behind [**].for,"]);
    // whole documents, and only the ones that the other conditions fit
    let ask = [
        "get",
        "d.yml",
        "spec.x",
        "--where",
        "kind=A",
        "--without",
        "spec.replicas",
    ];
    let one = "d.yml: 1 document has null or nothing behind spec.replicas, so --without leaves it out\n";
    place.run(&ask).expect(0, "2\n", &[one]);
    let set = [
        "set",
        "d.yml",
        "spec.x",
        "9",
        "--where",
        "kind=A",
        "--without",
        "spec.replicas",
        "--dry-run",
    ];
    place.run(&set).says(0, &[one]);
    // one file gets the key also at entries that lack it, a folder does not
    let set = ["rules[*].alert", "z", "--without", "rules[*].for", "--dry-run"];
    place
        .run(&[&["set", "r.yml"], &set[..]].concat())
        .says(0, &[&format!("r.yml: 3 entries {empty}")]);
    place
        .run(&[&["set", "k"], &set[..]].concat())
        .says(0, &[&format!("k: 4 entries {empty}")]);
    let fill = [
        "set",
        "r.yml",
        "rules[*].for",
        "1m",
        "rules[*].x",
        "1",
        "--without",
        "rules[*].for",
        "--dry-run",
    ];
    place.run(&fill).says(0, &[&format!("r.yml: 3 entries {empty}")]);
    let delete = [
        "delete",
        "r.yml",
        "rules[*].alert",
        "--without",
        "rules[*].for",
        "--dry-run",
    ];
    place.run(&delete).says(0, &[&format!("r.yml: 2 entries {empty}")]);
    // --where finds them, a value is no question for the key, and a text can be empty
    for arguments in [
        ["rules[*].alert", "--where", "rules[*].for"],
        ["rules[*].alert", "--without", "rules[*].for=5m"],
        ["rules[5].alert", "--without", "rules[5].for"],
    ] {
        let ran = place.run(&[&["get", "r.yml"], &arguments[..]].concat());
        assert!(
            ran.code == 0 && !ran.messages.contains("null or nothing"),
            "{}",
            ran.messages
        );
    }
}

#[test]
fn a_note_counts_what_fits_but_does_not_have_the_path() {
    let documents = "kind: A\nspec: {x: 1}\n---\nkind: A\nspec: {y: 2}\n---\nkind: B\nspec: {}\n";
    let place = Workplace::new(&[("r.yml", RULES), ("k/a.yml", documents), ("k/b.yml", documents)]);
    let without = ["rules[*].alert", "--without", "rules[*].for"];
    let one = "note: r.yml: 1 more entry fits, but has no alert\n";
    for command in ["get", "paths"] {
        place.run(&[&[command, "r.yml"], &without[..]].concat()).says(0, &[one]);
    }
    for (arguments, output, note) in [
        (["r.yml", "rules[*].alert", "--where", "rules[*].for=5m"], "A\n", None),
        (
            ["r.yml", "rules[*].alert", "--where", "rules[*].record=c"],
            "",
            Some("r.yml: 1 entry fits, but has no alert\n"),
        ),
        (
            ["r.yml", "rules[*].for", "--without", "rules[*].for"],
            "",
            Some("r.yml: 2 entries fit, but have no for\n"),
        ),
        (
            ["k", "spec.x", "--where", "kind=A"],
            "1\n1\n",
            Some("k: 2 more documents fit, but have no spec.x\n"),
        ),
        (
            ["k/a.yml", "spec.x", "--where", "kind=B"],
            "",
            Some("k/a.yml: 1 document fits, but has no spec.x\n"),
        ),
        (["r.yml", "[**].alert", "--without", "[**].for"], "B\n", None),
    ] {
        let ran = place.run(&[&["get"], &arguments[..]].concat());
        ran.expect(0, output, &[note.unwrap_or_default()]);
        assert_eq!(ran.messages.contains("but ha"), note.is_some(), "{}", ran.messages);
    }
    // without a condition nobody asked which entries fit
    let ran = place.run(&["get", "r.yml", "rules[*].alert"]);
    assert_eq!((ran.code, ran.messages.as_str()), (0, ""));
}

#[test]
fn a_tip_for_another_operator_has_no_quotes_of_the_other_language() {
    let place = Workplace::new(&[(
        "c.yml",
        "services:\n  a: {image: x, restart: always}\n  b: {image: y, restart: \"no\"}\n",
    )]);
    for (operator, value, flag, output) in [
        ("==", "\"always\"", "--where", "x\n"),
        (" == ", "\"always\"", "--where", "x\n"),
        ("==", "'always'", "--where", "x\n"),
        (" != ", "\"always\"", "--without", "y\n"),
        ("==", "always", "--where", "x\n"),
    ] {
        let condition = format!("services[*].restart{operator}{value}");
        let ran = place.run(&["get", "c.yml", "services[*].image", "--where", &condition]);
        ran.says(
            2,
            &[&format!(
                "get c.yml 'services[*].image' {flag} 'services[*].restart=always'\n"
            )],
        );
        let copied = ["get", "c.yml", "services[*].image", flag, "services[*].restart=always"];
        place.run(&copied).expect(0, output, &[]);
    }
}

#[test]
fn a_command_for_one_value_names_the_keys_and_no_star() {
    let place = Workplace::new(&[
        ("c.yml", "services:\n  web: {image: x}\n  db: {image: y}\n"),
        ("p/web.yml", "image: z\n"),
    ]);
    for arguments in [
        vec!["why", "c.yml", "services.*"],
        vec!["edit", "c.yml", "services.*.image"],
        vec!["why", "c.yml", "services.**"],
        vec!["split", "c.yml", "--at", "services.*", "-o", "parts"],
        vec!["combine", "p", "--into", "c.yml", "--at", "services.*"],
    ] {
        let ran = place.run(&arguments);
        ran.says(
            2,
            &["there is nothing at services.*", ": the keys are web, db (line 2)\n"],
        );
        assert!(!ran.messages.contains("[*]"), "{}", ran.messages);
    }
    // these take all of them
    for command in ["get", "paths", "delete"] {
        place
            .run(&[command, "c.yml", "services.*"])
            .says(2, &[&format!("ymlio {command} c.yml 'services[*]'\n")]);
    }
    for path in [".services[]", "$.services[*]"] {
        for arguments in [
            vec!["why", "c.yml", path],
            vec!["combine", "p", "--into", "c.yml", "--at", path],
        ] {
            let ran = place.run(&arguments);
            ran.says(2, &["ymlio get --path c.yml 'services[*]' lists them\n"]);
            assert!(!ran.messages.contains("did you mean"), "{}", ran.messages);
        }
    }
    place
        .run(&["get", "--path", "c.yml", "services[*]"])
        .expect(0, "services.web\nservices.db\n", &[]);
}

#[test]
fn an_item_of_a_map_and_a_key_in_brackets_get_a_command() {
    let place = place();
    place.write("p.json", "{\"types\": {\"@types/node\": \"1\"}}\n");
    place.write("shops/one.yml", COMPOSE);
    place.write("shops/two.yml", COMPOSE);
    let item = "services[image=postgres:17].image";
    let where_ = "'services[*].image' postgres:18 --where 'services[*].image=postgres:17'";
    let on_map = "tip: [key=value] is an item of a list, for the entries of a map: ymlio";
    for (arguments, message, tip) in [
        (
            vec!["set", "compose.yml", item, "postgres:18"],
            "this is a map, not a list",
            format!("{on_map} set compose.yml {where_}\n"),
        ),
        (
            vec!["set", "shops", item, "postgres:18"],
            "none of the 2 files has services[image=postgres:17].image\n",
            format!("{on_map} set shops {where_}\n"),
        ),
        (
            vec!["set", "k8s", "spec.*[name=log/x].image", "fluent:2"],
            "none of the 2 files has",
            "did you mean ymlio set k8s 'spec[*][name=log/x].image' fluent:2\n".to_string(),
        ),
        (
            vec!["get", "p.json", "types[\"@types/node\"]"],
            "is written as for yq",
            "did you mean ymlio get p.json types.@types/node\n".to_string(),
        ),
    ] {
        place.run(&arguments).expect(2, "", &[message, &tip]);
    }
    place
        .run(&[
            "set",
            "shops",
            "services[*].image",
            "postgres:18",
            "--where",
            "services[*].image=postgres:17",
        ])
        .says(0, &["2 values in 2 files changed"]);
}

#[test]
fn many_images_get_a_new_tag_and_keep_their_names() {
    const IMAGES: &str = "a: {image: \"io/shop/a:1\"} # one\nb: {image: &b io/shop/b:1@sha256:0a}\nc: {image: *b}\nd: {image: other:1}\n\
                          e: {image: 'io/shop/e:${TAG:-1}'}\nf: {image: {name: io/shop/f}}\ng: {}\n";
    let place = Workplace::new(&[("x/one.yml", IMAGES), ("x/two.yml", "image: io/shop/z\n")]);
    let set = ["set", "x/one.yml", "[*].image", "io/shop/*:2.0", "--tag"];
    let notes = [
        "note: x/one.yml: 1 image with a variable in the tag, left as it is\n",
        "removed, because the new tag has another one\n",
        "changed x/one.yml (2 lines changed, 5 stay exactly as they are)\n",
    ];
    place.run(&set).expect(0, "", &notes);
    let expected = IMAGES.replace("a:1\"", "a:2.0\"").replace("b:1@sha256:0a", "b:2.0");
    assert_eq!(place.read("x/one.yml"), expected);
    place.run(&set).says(0, &["x/one.yml stays as it is"]);
    let folder = ["set", "x", "[**].image", "*/z:3", "--tag"];
    place
        .run(&folder)
        .says(0, &["x/two.yml:1  image  changed\n1 value in 1 file changed"]);
    assert_eq!(place.read("x/one.yml"), expected);
    let before = place.all();
    for (more, message) in [
        (
            vec!["[*].image", "io/shpo/*:2", "--tag"],
            "no image at [*].image has the name io/shpo/*",
        ),
        (vec!["[*].image", "2.0", "--tag"], "VALUE is a name and a tag"),
        (
            vec!["a.image", "*:2", "d.image", "*:2", "--tag"],
            "one PATH and one VALUE",
        ),
        (
            vec!["a.image", "*:2", "--tag", "--create"],
            "use --tag or --create, not both",
        ),
    ] {
        let arguments = [&["set", "x/one.yml"], &more[..]].concat();
        place.run(&arguments).expect(2, "", &[message]);
    }
    assert_eq!(place.all(), before);
}
