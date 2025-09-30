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
    place.run(&call).says(0, &["this is done already"]);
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
            vec!["folder", "a", "b"],
            vec!["move changes one file, not a folder or a pattern"],
        ),
        (
            vec!["compose.yml", "services[*].env", "env"],
            vec!["move takes one entry, and services[*].env can be several"],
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
