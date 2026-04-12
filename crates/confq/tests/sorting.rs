//! `sort`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const COMPOSE: &str = "# the shop\nservices:\n  web:\n    image: nginx # new\n    environment: {TZ: UTC, A: 1}\n\n  # the data\n  \
                       db:\n    image: postgres\n    environment: [B=1, A=2]\nname: shop\n";
const PORTS: &str = "ports:\n  - name: web\n    port: 443\n  # inside\n  - {name: admin, port: 80}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("ports.yml", PORTS),
        (
            "k8s/a.yml",
            "kind: Service\nspec: {b: 1, a: 2}\n---\nkind: Pod\nspec: {b: 1, a: 2}\n",
        ),
        ("k8s/b.yml", "kind: Service\nspec:\n  b: 1\n  a: 2\n"),
        ("k8s/c.yml", "kind: Job\n"),
    ])
}

#[test]
fn entries_change_their_places_with_their_comments() {
    let place = place();
    let call = ["sort", "compose.yml", "services"];
    let shown = place.run(&[&call[..], &["-n"]].concat());
    shown.says(0, &["dry run, nothing was written ("]);
    assert_eq!(place.read("compose.yml"), COMPOSE);
    place.run(&call).says(0, &["changed compose.yml ("]);
    let sorted = "# the shop\nservices:\n  # the data\n  db:\n    image: postgres\n    environment: [B=1, A=2]\n\n  web:\n    \
                  image: nginx # new\n    environment: {TZ: UTC, A: 1}\nname: shop\n";
    assert_eq!(place.read("compose.yml"), sorted);
    place
        .run(&call)
        .expect(0, "", &["compose.yml stays as it is, nothing is different\n"]);
    let printed = place.run_with("b: 1\na: 2\n", &["sort", "-", ""]);
    printed.expect(0, "a: 2\nb: 1\n", &[""]);
}

#[test]
fn lists_need_a_flag_and_the_tip_is_the_whole_command() {
    let place = place();
    for (words, messages) in [
        (
            vec!["sort", "ports.yml", "ports"],
            [
                "all of them have name, port\n",
                "tip: confq sort ports.yml ports --by name\n",
            ],
        ),
        (
            vec!["sort", "compose.yml", "services.db.environment"],
            [
                "their order can have a meaning",
                "services.db.environment --values sorts it\n",
            ],
        ),
        (
            vec!["sort", "compose.yml", "services", "--by", "image"],
            ["services is a map, and only a list", ""],
        ),
        (
            vec!["sort", "ports.yml", "ports", "--by", "prot"],
            ["ports cannot be sorted: an item has no prot", ""],
        ),
        (
            vec!["sort", "ports.yml", "ports", "--by", "[0]"],
            ["--by needs a key of the items", ""],
        ),
        (
            vec!["sort", "ports.yml", "ports", "--by", "name", "--values"],
            ["use --by or --values, not both", ""],
        ),
        (
            vec!["sort", "ports.yml"],
            ["PATH is missing", "tip: '' sorts the keys of the whole file"],
        ),
        (
            vec!["sort", "compose.yml", "name"],
            ["name is a single value, and only a map or a list", ""],
        ),
        (
            vec!["sort", "compose.yml", "servces"],
            ["there is nothing at servces", "sort compose.yml services\n"],
        ),
    ] {
        place.run(&words).says(2, &messages);
    }
    assert_eq!(
        (place.read("ports.yml").as_str(), place.read("compose.yml").as_str()),
        (PORTS, COMPOSE)
    );
    place
        .run(&["sort", "ports.yml", "ports", "--by", "port"])
        .says(0, &["changed ports.yml"]);
    let sorted = "ports:\n  # inside\n  - {name: admin, port: 80}\n  - name: web\n    port: 443\n";
    assert_eq!(place.read("ports.yml"), sorted);
}

#[test]
fn a_star_sorts_every_map_and_leaves_out_single_values() {
    let place = place();
    let ran = place.run(&["sort", "compose.yml", "services[*]"]);
    ran.expect(
        0,
        "",
        &["compose.yml:3  services.web  sorted\ncompose.yml:8  services.db   sorted\n"],
    );
    assert!(
        place
            .read("compose.yml")
            .contains("  db:\n    environment: [B=1, A=2]\n    image: postgres\n")
    );
    let environment = ["sort", "compose.yml", "services[*].environment"];
    place
        .run(&environment)
        .says(2, &["services.db.environment is a list of single values"]);
    // [**] does not touch a list without a flag
    let deep = place.run(&["sort", "compose.yml", "[**].environment"]);
    deep.says(0, &["compose.yml:4  services.web.environment  sorted\n"]);
    assert!(place.read("compose.yml").contains("{A: 1, TZ: UTC}") && place.read("compose.yml").contains("[B=1, A=2]"));
    let all = place.run(&[&environment[..], &["--values"]].concat());
    all.says(0, &["services.db.environment  sorted\n"]);
    assert!(place.read("compose.yml").contains("[A=2, B=1]"));
    let single = place.run(&["sort", "compose.yml", "services[*].image"]);
    single.says(2, &["2 values at services[*].image, but no map that can be sorted"]);
}

#[test]
fn a_folder_is_sorted_as_a_whole_or_not_at_all() {
    let place = place();
    let before = place.all();
    let shown = place.run(&["sort", "k8s", "spec", "--where", "kind=Service", "-n"]);
    shown.expect(
        0,
        "k8s/a.yml:2  spec  sorted\nk8s/b.yml:2  spec  sorted\n",
        &["2 values in 2 files would change"],
    );
    place.run(&["sort", "k8s", "spec"]).says(2, &["2 documents have spec"]);
    assert_eq!(place.all(), before);
    place
        .run(&["sort", "k8s", "spec", "--where", "kind=Service"])
        .says(0, &["2 values in 2 files changed"]);
    let first = "kind: Service\nspec: {a: 2, b: 1}\n---\nkind: Pod\nspec: {b: 1, a: 2}\n";
    assert_eq!(place.read("k8s/a.yml"), first);
    assert_eq!(place.read("k8s/b.yml"), "kind: Service\nspec:\n  a: 2\n  b: 1\n");
}

#[test]
fn inner_and_outer_maps_are_sorted_in_one_call() {
    let place = Workplace::new(&[("a.yml", "s:\n  d: {y: 1, x: 2}\n  # c\n  c: 1\na: 1\n")]);
    let ran = place.run(&["sort", "a.yml", "", "s", "s.d"]);
    ran.says(0, &["changed a.yml"]);
    assert_eq!(place.read("a.yml"), "a: 1\ns:\n  # c\n  c: 1\n  d: {x: 2, y: 1}\n");
    let line = place.run_with("s:\n  b: 1\n  a: 1\n", &["sort", "a.yml:2"]);
    line.expect(0, "", &["a.yml stays as it is"]);
}

#[test]
fn comments_that_stay_are_named() {
    let place = Workplace::new(&[(
        "a.yml",
        "# all\nz: 1\ny: 1\n\n# Tools\nd: 1\nc: 1\n\n# alone\n\nb: 1\na: 1\n# e: 1\n",
    )]);
    place.run(&["sort", "a.yml", ""]).says(
        0,
        &[
            "note: a.yml: line 1: the comment at the top stays",
            "line 5: \"# Tools\" stays as a heading, it was above \"d\" and is now above \"c\"\n",
            "line 13: \"# e: ...\" stays at the end, it was below \"a\" and is now below \"b\"\n",
            "the document has 3 parts with a comment between them, and each part is sorted on its own\n",
        ],
    );
    let sorted = "# all\ny: 1\nz: 1\n\n# Tools\nc: 1\nd: 1\n\n# alone\n\na: 1\nb: 1\n# e: 1\n";
    assert_eq!(place.read("a.yml"), sorted);
}
