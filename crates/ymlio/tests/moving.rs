//! `move`.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const COMPOSE: &str = "services:\n  web:\n    image: nginx # new\n    # secrets\n    env:\n      TOKEN: hunter2\n  db:\n    \
                       image: postgres\n    # ports: [5432]\nname: shop\n";
const PARTS: &str =
    "kind: Service\nmetadata: {app: web, labels: {}}\n---\nkind: Pod\nmetadata: {app: db, labels: {}}\n";

fn place() -> Workplace {
    Workplace::new(&[("compose.yml", COMPOSE), ("k8s.yml", PARTS), ("folder/a.yml", "a: 1\n")])
}

#[test]
fn an_entry_goes_to_another_map() {
    let place = place();
    let call = ["move", "compose.yml", "services.web.env", "services.db.environment"];
    let shown = place.run(&[&call[..], &["-n"]].concat());
    shown.says(
        0,
        &["dry run, nothing was written (4 lines added, 3 removed, 7 stay exactly as they are)"],
    );
    assert_eq!(place.read("compose.yml"), COMPOSE);
    place
        .run(&call)
        .expect(0, "", &["changed compose.yml (4 lines added, 3 removed"]);
    let moved = "services:\n  web:\n    image: nginx # new\n  db:\n    image: postgres\n    # ports: [5432]\n\n    # secrets\n    \
                 environment:\n      TOKEN: hunter2\nname: shop\n";
    assert_eq!(place.read("compose.yml"), moved);
    place.run(&call).says(
        0,
        &["services.db.environment is there already and services.web.env is not"],
    );
    assert_eq!(place.read("compose.yml"), moved);
    let printed = place.run_with("a: {b: 1}\nc:\n  d: 1\n", &["move", "-", "a.b", "c.e"]);
    printed.expect(0, "a: {}\nc:\n  d: 1\n  e: 1\n", &[""]);
}

#[test]
fn the_same_map_is_a_rename() {
    let place = place();
    let call = ["move", "compose.yml", "services.web", "services.site"];
    place.run(&call).expect(
        0,
        "",
        &["changed compose.yml (1 line changed, 9 stay exactly as they are)"],
    );
    assert_eq!(place.read("compose.yml"), COMPOSE.replace("  web:", "  site:"));
    let same = ["move", "compose.yml", "services.site", "services.site"];
    place.run(&same).expect(0, "", &["compose.yml stays as it is"]);
}

#[test]
fn an_entry_stays_in_its_document() {
    let place = place();
    let call = ["move", "k8s.yml", "metadata.app", "metadata.labels.name"];
    let ran = place.run(&call);
    ran.says(
        2,
        &["2 documents have this path", "metadata.labels.name --document 1\n"],
    );
    assert_eq!(place.read("k8s.yml"), PARTS);
    place
        .run(&[&call[..], &["--where", "kind=Pod"]].concat())
        .says(0, &["k8s.yml:5  metadata.app  moved to metadata.labels.name\n"]);
    let one = PARTS.replace("{app: db, labels: {}}", "{labels: {name: db}}");
    assert_eq!(place.read("k8s.yml"), one);
    place.write("k8s.yml", PARTS);
    place.run(&[&call[..], &["--all-documents"]].concat()).says(
        0,
        &["k8s.yml:2  metadata.app  moved to", "k8s.yml:5  metadata.app  moved to"],
    );
    // the second document has no map there, so the first one stays too
    let text = PARTS.replace("db, labels: {}", "db");
    place.write("k8s.yml", &text);
    let refused = place.run(&[&call[..], &["--all-documents"]].concat());
    refused.says(
        2,
        &["there is no map at metadata.labels, so it has to be written first"],
    );
    assert_eq!(place.read("k8s.yml"), text);
}

#[test]
fn a_move_that_is_not_clear_changes_nothing_and_shows_no_value() {
    let place = place();
    let before = place.all();
    for (words, messages) in [
        (vec!["compose.yml"], vec!["PATH is missing"]),
        (vec!["compose.yml", "name"], vec!["NEW-PATH is missing"]),
        (
            vec!["compose.yml", "a", "b", "c"],
            vec!["\"c\" is one argument too many"],
        ),
        (
            vec!["compose.yml:3", "a", "b"],
            vec!["move needs two paths and no line"],
        ),
        (
            vec!["compose.yml", "services[*].env", "env"],
            vec!["PATH and NEW-PATH need the same number of [*]"],
        ),
        (
            vec!["compose.yml", "services.web.env", "services[*].env"],
            vec!["PATH and NEW-PATH need the same number of [*]"],
        ),
        (
            vec!["compose.yml", "[**].env", "[**].variables"],
            vec!["move takes no [**]", "[*] is every entry of a map or a list"],
        ),
        (
            vec!["compose.yml", "services[*].image", "services[*].env.image"],
            vec!["services.db.image cannot be moved to services.db.env.image: there is no map at services.db.env"],
        ),
        (
            vec!["compose.yml", "services.wbe.env", "services.db.env"],
            vec!["did you mean ymlio move compose.yml services.web.env services.db.env\n"],
        ),
        (
            vec!["compose.yml", "services.web.env", "services.db.image"],
            vec!["services.db.image is there already, on line 8\n"],
        ),
        (
            vec!["compose.yml", "services.db.image", "services.web.env.TOKEN"],
            vec!["services.web.env.TOKEN is there already, on line 6\n"],
        ),
        (
            vec!["compose.yml", "services.db.image", "services.web.env.TOKEN.x"],
            vec!["services.web.env.TOKEN is a single value and no map\n"],
        ),
    ] {
        let ran = place.run(&[&["move"], words.as_slice()].concat());
        ran.says(2, &messages);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    assert_eq!(place.all(), before);
}

const SWARM: &str = "services:\n  web:\n    # for the list of teams\n    labels: {team: shop}\n    deploy:\n      replicas: 2\n  db:\n    \
                     labels: {team: data}\n    deploy:\n      replicas: 1\n  cache:\n    deploy: {}\n";

#[test]
fn a_star_moves_the_entry_of_each_map() {
    let place = Workplace::new(&[("swarm.yml", SWARM)]);
    let call = ["move", "swarm.yml", "services[*].labels", "services[*].deploy.labels"];
    place.run(&call).expect(
        0,
        "",
        &[
            "swarm.yml:6   services.web.labels  moved to services.web.deploy.labels\n",
            "swarm.yml:10  services.db.labels   moved to services.db.deploy.labels\n",
        ],
    );
    let after = "services:\n  web:\n    deploy:\n      replicas: 2\n      # for the list of teams\n      labels: {team: shop}\n  db:\n    \
                 deploy:\n      replicas: 1\n      labels: {team: data}\n  cache:\n    deploy: {}\n";
    assert_eq!(place.read("swarm.yml"), after);
    place
        .run(&call)
        .expect(0, "", &["swarm.yml stays as it is, nothing is different"]);
    // in the same map, it is a new name for all of them
    place.write("swarm.yml", SWARM);
    let ran = place.run(&["move", "swarm.yml", "services[*].labels", "services[*].marks"]);
    ran.expect(0, "", &["services.db.labels   moved to services.db.marks\n"]);
    assert!(!ran.messages.contains("nothing changes there"), "{}", ran.messages);
    assert_eq!(place.read("swarm.yml"), SWARM.replace("labels:", "marks:"));
    place.write("swarm.yml", SWARM);
    let one = [&call[..], &["--where", "services[*].deploy.replicas=1"]].concat();
    place.run(&one).says(0, &["services.db.labels  moved to"]);
    assert!(
        place
            .read("swarm.yml")
            .contains("    labels: {team: shop}\n    deploy:")
    );
}

#[test]
fn a_folder_moves_the_entry_in_all_files_or_in_none() {
    let place = Workplace::new(&[
        ("k/a.yml", "app: web # a\nmetadata:\n  labels: {}\n"),
        ("k/b.yml", "app: db\nmetadata:\n  labels:\n    x: 1\n"),
        ("k/c.yml", "other: 1\n"),
    ]);
    let before = place.all();
    let call = ["move", "k", "app", "metadata.labels.app"];
    place.run(&[&call[..], &["-n"]].concat()).expect(
        0,
        "k/a.yml:1  app  moved to metadata.labels.app\nk/b.yml:1  app  moved to metadata.labels.app\n",
        &["2 values in 2 files would change, 1 file has no such value. Nothing was written."],
    );
    assert_eq!(place.all(), before);
    place
        .run(&call)
        .says(0, &["2 values in 2 files changed, 1 file has no such value"]);
    assert_eq!(place.read("k/a.yml"), "metadata:\n  labels:\n    app: web # a\n");
    assert_eq!(place.read("k/b.yml"), "metadata:\n  labels:\n    x: 1\n    app: db\n");
    place.run(&call).says(
        0,
        &[
            "metadata.labels.app is there already and app is not",
            "nothing to change in 3 files",
        ],
    );
    place.write("k/a.yml", "app: web\n");
    place.write("k/b.yml", "app: db\nmetadata:\n  labels:\n    x: 1\n");
    let before = place.all();
    place.run(&call).says(
        2,
        &[
            "k/a.yml: app cannot be moved to metadata.labels.app",
            "nothing was written",
        ],
    );
    assert_eq!(place.all(), before);
}

#[test]
fn rename_with_the_path_of_another_map_names_move() {
    let place = place();
    let call = ["rename", "compose.yml", "services.web.env", "services.db.env"];
    place.run(&call).expect(
        2,
        "",
        &["ymlio move compose.yml services.web.env services.db.env puts it into the other map\n"],
    );
    assert_eq!(place.read("compose.yml"), COMPOSE);
    place
        .run(&["rename", "compose.yml:5", "services.db.env"])
        .says(0, &["changed compose.yml (1 line changed"]);
}

#[test]
fn no_note_says_that_an_entry_of_the_next_document_stays() {
    let place = Workplace::new(&[("k.yml", "a:\n  b: 1\n---\na:\n  b: 2\n---\nc: {b: 3}\n")]);
    let moved = place.run(&["move", "k.yml", "a.b", "a.d", "--all-documents"]);
    moved.says(0, &["b is also at c.b, nothing changes there"]);
    assert!(!moved.messages.contains("also at a.b"), "{}", moved.messages);
    assert_eq!(place.read("k.yml"), "a:\n  d: 1\n---\na:\n  d: 2\n---\nc: {b: 3}\n");
}

#[test]
fn a_move_to_the_same_place_in_another_spelling_is_no_change() {
    let text = "a: 1\nb: {c: 2}\n";
    let place = Workplace::new(&[("k/a.yml", text)]);
    let nothing = "{\n  \"written\": false,\n  \"changes\": [],\n  \"skipped\": []\n}\n";
    for (from, to) in [("a", "/a"), ("/a", "a"), ("b.c", "/b/c")] {
        for file in ["k", "k/a.yml"] {
            place
                .run(&["move", file, from, to, "--format", "json"])
                .expect(0, nothing, &[""]);
        }
        place
            .run(&["move", "k", from, to])
            .expect(0, "", &["nothing to change in 1 file\n"]);
    }
    assert_eq!(place.read("k/a.yml"), text);
}
