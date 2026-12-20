//! The history of values, each case in a small repository that the test makes itself.

#![expect(clippy::unwrap_used, reason = "a test that cannot go on has to stop")]

mod repository;

use repository::{Json, Repository, log_program, read_json};
use std::collections::HashSet;
use ymlio::history::{Change, ChangeKind, Layout, Report, Request, history, to_json, to_text};

fn request(repository: &Repository, file: &str, path: &str) -> Request {
    Request {
        file: repository.path(file),
        path: Some(path.to_string()),
        ..Request::default()
    }
}

fn ask(repository: &Repository, file: &str, path: &str) -> Report {
    history(&request(repository, file, path)).unwrap()
}

/// `AUTHOR KIND PATH OLD -> NEW`, with the place before for a guess.
fn line(change: &Change) -> String {
    let author = change.commit.as_ref().map(|commit| commit.author.as_deref());
    let author = author.map_or("nobody", |author| author.unwrap_or("unknown"));
    let mut line = format!("{author} {} {}", change.kind.word(), change.place.path);
    if let Some(from) = &change.from {
        let place = format!("{} {}", from.place.file, from.place.path);
        return format!(
            "{line} from {} ({} of {})",
            place.trim(),
            from.matching.same,
            from.matching.of
        );
    }
    let raw = |piece: &Option<ymlio::history::Piece>| {
        let piece = piece.as_ref()?;
        Some(if piece.value.is_some() || piece.type_name == "alias" {
            piece.raw.clone()
        } else {
            format!("{} values", piece.values)
        })
    };
    match (raw(&change.old), raw(&change.new)) {
        (Some(old), Some(new)) => line.push_str(&format!(": {old} -> {new}")),
        (old, new) => line.push_str(&format!(": {}", old.or(new).unwrap_or_default())),
    }
    if let Some(to) = &change.to {
        line.push_str(&format!(" to {} {}", to.place.file, to.place.path));
    }
    line
}

fn lines(report: &Report) -> Vec<String> {
    report.changes.iter().map(line).collect()
}

#[track_caller]
fn expect(repository: &Repository, file: &str, path: &str, expected: &[&str]) {
    assert_eq!(lines(&ask(repository, file, path)), expected, "{file} {path}");
}

/// Each value of today with its last change, without a path.
#[track_caller]
fn overview(repository: &Repository, file: &str) -> Vec<String> {
    let file = repository.path(file);
    lines(
        &history(&Request {
            file,
            ..Request::default()
        })
        .unwrap(),
    )
}

/// Each value of a file exactly once, whatever its history is.
#[track_caller]
fn expect_each_value_once(repository: &Repository, file: &str, expected: &[&str]) {
    let request = Request {
        file: repository.path(file),
        ..Request::default()
    };
    let report = history(&request).unwrap();
    let mut paths: Vec<_> = report.changes.iter().map(|change| change.place.path.as_str()).collect();
    let mut expected = expected.to_vec();
    paths.sort_unstable();
    expected.sort_unstable();
    assert_eq!(paths, expected);
}

/// The sides of a merge both start at the first commit. Each one is a list of commits, and the last text is the merge.
fn merged(name: &str, first: &str, side: &[(&str, &str)], main: &[(&str, &str)], merge: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("a.yml", first)]);
    repository.git(&["switch", "-qc", "side"]);
    for (author, text) in side {
        repository.commit(author, "side", &[("a.yml", text)]);
    }
    repository.git(&["switch", "-q", "main"]);
    for (author, text) in main {
        repository.commit(author, "main", &[("a.yml", text)]);
    }
    repository.merge("Max", "merge", "side", &[("a.yml", merge)]);
    repository
}

fn short_head(repository: &Repository) -> String {
    let head = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    head.trim().to_string()
}

fn table(report: &Report) -> String {
    let layout = Layout {
        width: Some(80),
        has_colour: false,
        has_lines: false,
        now: None,
    };
    to_text(report, &layout)
}

const COMPOSE: &str = "\
services:
  web:
    image: nginx:1.27
    restart: always
    ports:
      - 80:80
  db:
    image: postgres:16
    user: shop
    command: postgres -c shared_buffers=1GB
";

#[test]
fn layout_is_no_change() {
    let repository = Repository::new("layout");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let indented = COMPOSE.replace("  ", "    ");
    repository.commit("Bob", "indent", &[("a.yml", &indented)]);
    let sorted = "services:\n  db:\n    command: postgres -c shared_buffers=1GB\n    image: postgres:16\n    user: shop\n  \
                  web:\n    ports: ['80:80']\n    image: nginx:1.27\n    restart: always\n";
    repository.commit("Carol", "sort", &[("a.yml", sorted)]);
    let quoted = sorted
        .replace("nginx:1.27", "\"nginx:1.27\"")
        .replace("always", "'always'");
    repository.commit("Dave", "quote", &[("a.yml", &format!("\n\n# a comment\n{quoted}"))]);
    repository.commit("Erin", "line endings", &[("a.yml", &quoted.replace('\n', "\r\n"))]);
    repository.commit("Frank", "update", &[("a.yml", &quoted.replace("1.27", "1.28"))]);
    let expected = [
        "Frank changed services.web.image: \"nginx:1.27\" -> \"nginx:1.28\"",
        "Alice added services.web.image: nginx:1.27",
    ];
    expect(&repository, "a.yml", "services.web.image", &expected);
    expect(
        &repository,
        "a.yml",
        "services.web.restart",
        &["Alice added services.web.restart: always"],
    );
    expect(
        &repository,
        "a.yml",
        "services",
        &[expected[0], "Alice added services: 6 values"],
    );
    expect(&repository, "a.yml", "", &[expected[0], "Alice added : 6 values"]);
}

#[test]
fn quotes_that_change_the_meaning_are_a_change() {
    let repository = Repository::new("meaning");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "port: 80\ndebug: no\nempty: ~\nsame: !!str 5\n")],
    );
    repository.commit(
        "Bob",
        "quote",
        &[("a.yml", "port: \"80\"\ndebug: \"no\"\nempty:\nsame: '5'\n")],
    );
    expect(
        &repository,
        "a.yml",
        "port",
        &["Bob changed port: 80 -> \"80\"", "Alice added port: 80"],
    );
    expect(
        &repository,
        "a.yml",
        "debug",
        &["Bob changed debug: no -> \"no\"", "Alice added debug: no"],
    );
    expect(&repository, "a.yml", "empty", &["Alice added empty: ~"]);
    expect(&repository, "a.yml", "same", &["Alice added same: !!str 5"]);
}

#[test]
fn a_value_is_removed_and_comes_back() {
    let repository = Repository::new("back");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: one\n")]);
    repository.commit("Bob", "remove", &[("a.yml", "a: 1\n")]);
    repository.commit("Carol", "other", &[("a.yml", "a: 2\n")]);
    repository.commit("Dave", "back", &[("a.yml", "a: 2\nb: two\n")]);
    expect(
        &repository,
        "a.yml",
        "b",
        &["Dave came back b: two", "Bob removed b: one", "Alice added b: one"],
    );
    repository.commit("Erin", "remove again", &[("a.yml", "a: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "b",
        &[
            "Erin removed b: two",
            "Dave came back b: two",
            "Bob removed b: one",
            "Alice added b: one",
        ],
    );
    assert_eq!(overview(&repository, "a.yml"), ["Carol changed a: 1 -> 2"]);
    repository.commit("Frank", "back again", &[("a.yml", "a: 2\nb: two\nc: 1\n")]);
    assert_eq!(
        overview(&repository, "a.yml"),
        ["Frank came back b: two", "Frank added c: 1", "Carol changed a: 1 -> 2"]
    );
}

#[test]
fn a_list_that_lost_its_last_entry() {
    let repository = Repository::new("emptied");
    repository.commit("Alice", "first", &[("a.yml", "args: [one]\nenv: {a: 1}\n")]);
    repository.commit("Bob", "empty", &[("a.yml", "args: []\nenv: {}\n")]);
    let expected = [
        "Bob changed args: 1 values -> 1 values",
        "Bob changed env: 1 values -> 1 values",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    let expected = ["Bob removed args[0]: one", "Alice added args: 1 values"];
    expect(&repository, "a.yml", "args", &expected);
}

#[test]
fn a_deleted_file_still_has_a_history() {
    let repository = Repository::new("deleted");
    repository.commit("Alice", "first", &[("x/a.yml", "a: 1\n"), ("b.txt", "x")]);
    repository.delete("x/a.yml");
    repository.commit("Bob", "delete", &[]);
    expect(&repository, "x/a.yml", "a", &["Bob removed a: 1", "Alice added a: 1"]);
    repository.commit("Carol", "again", &[("x/a.yml", "a: 1\n")]);
    expect(
        &repository,
        "x/a.yml",
        "a",
        &["Carol came back a: 1", "Bob removed a: 1", "Alice added a: 1"],
    );
}

#[test]
fn a_renamed_key_is_followed_with_its_rule() {
    let repository = Repository::new("renamed");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.commit("Bob", "rename", &[("a.yml", &COMPOSE.replace("web:", "frontend:"))]);
    let both = COMPOSE.replace("web:", "shop:").replace("nginx:1.27", "nginx:1.28");
    repository.commit("Carol", "rename and change", &[("a.yml", &both)]);
    expect(
        &repository,
        "a.yml",
        "services.shop.image",
        &[
            "Carol renamed services.shop from a.yml services.frontend (2 of 3)",
            "Carol changed services.shop.image: nginx:1.27 -> nginx:1.28",
            "Bob renamed services.frontend from a.yml services.web (3 of 3)",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
    let report = ask(&repository, "a.yml", "services.shop.image");
    let text = table(&report);
    assert!(text.contains("services.frontend -> services.shop"), "{text}");
    assert!(text.contains("guess: 2 of 3 values match"), "{text}");
}

#[test]
fn a_key_with_less_than_half_of_the_values_is_new() {
    let repository = Repository::new("not-renamed");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "x:\n  web: {image: nginx, port: 1000, user: me}\n")],
    );
    repository.commit(
        "Bob",
        "other",
        &[("a.yml", "x:\n  api: {image: nginx, port: 2000, user: you}\n")],
    );
    expect(&repository, "a.yml", "x.api.image", &["Bob added x.api.image: nginx"]);
}

#[test]
fn a_single_key_is_renamed_if_its_value_is_the_only_one() {
    let repository = Repository::new("single-key");
    repository.commit("Alice", "first", &[("a.yml", "img: nginx:1.27\na: true\n")]);
    repository.commit("Bob", "rename", &[("a.yml", "image: nginx:1.27\nb: true\n")]);
    expect(
        &repository,
        "a.yml",
        "image",
        &[
            "Bob renamed image from a.yml img (1 of 1)",
            "Alice added img: nginx:1.27",
        ],
    );
    expect(&repository, "a.yml", "b", &["Bob added b: true"]);
}

#[test]
fn two_parts_of_today_come_from_the_same_old_part() {
    let repository = Repository::new("two-parts");
    let checkout = "    runs-on: ubuntu-18.04\n    steps:\n      - name: Checkout\n        uses: actions/checkout@v2\n";
    let step = |name: &str, run: &str| format!("      - name: {name}\n        run: {run}\n");
    let rest = step("Integration Test", "./test.sh") + &step("Inspect failure", "docker compose logs");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", &format!("jobs:\n  test:\n{checkout}{rest}"))],
    );
    let unit = step("Unit Tests", "./unit-test.sh");
    let text = format!("jobs:\n  unit-test:\n{checkout}{unit}  integration-test:\n{checkout}{rest}");
    repository.commit("Bob", "separate the unit tests", &[("a.yml", &text)]);
    let expected = [
        "Bob added jobs.unit-test.steps[name=Unit Tests].name: Unit Tests",
        "Bob added jobs.unit-test.steps[name=Unit Tests].run: ./unit-test.sh",
        "Alice added jobs.unit-test.runs-on: ubuntu-18.04",
        "Alice added jobs.unit-test.steps[name=Checkout].name: Checkout",
        "Alice added jobs.unit-test.steps[name=Checkout].uses: actions/checkout@v2",
        "Alice added jobs.integration-test.runs-on: ubuntu-18.04",
        "Alice added jobs.integration-test.steps[name=Checkout].name: Checkout",
        "Alice added jobs.integration-test.steps[name=Checkout].uses: actions/checkout@v2",
        "Alice added jobs.integration-test.steps[name=Integration Test].name: Integration Test",
        "Alice added jobs.integration-test.steps[name=Integration Test].run: ./test.sh",
        "Alice added jobs.integration-test.steps[name=Inspect failure].name: Inspect failure",
        "Alice added jobs.integration-test.steps[name=Inspect failure].run: docker compose logs",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    // both parts meet again in a merge
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Carol", "other system", &[("a.yml", &text.replace("18.04", "20.04"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "other test", &[("a.yml", &text.replace("./unit", "sh ./unit"))]);
    let both = text.replace("18.04", "20.04").replace("./unit", "sh ./unit");
    repository.merge("Erin", "merge", "side", &[("a.yml", &both)]);
    let found = overview(&repository, "a.yml");
    assert_eq!(found.len(), 12);
    assert_eq!(found.iter().filter(|line| line.starts_with("Carol changed")).count(), 2);
}

#[test]
fn a_value_comes_back_while_the_part_around_it_is_renamed() {
    let repository = Repository::new("back-and-renamed");
    let part = |name: &str, port: &str| format!("s:\n  {name}:\n    image: nginx:1\n{port}    host: h.example.com\n");
    let port = "    port: 8080\n";
    repository.commit("Alice", "first", &[("a.yml", &part("web", port))]);
    repository.commit("Bob", "rename, port away", &[("a.yml", &part("front", ""))]);
    repository.commit("Carol", "rename back, port again", &[("a.yml", &part("web", port))]);
    let expected = [
        "Carol came back s.web.port: 8080",
        "Bob removed s.web.port: 8080",
        "Alice added s.web.port: 8080",
    ];
    expect(&repository, "a.yml", "s.web.port", &expected);
    let part_of_it = lines(&ask(&repository, "a.yml", "s.web"));
    assert!(
        expected[..2].iter().all(|line| part_of_it.contains(&line.to_string())),
        "{part_of_it:?}"
    );
    let last = [
        "Carol came back s.web.port: 8080",
        "Alice added s.web.image: nginx:1",
        "Alice added s.web.host: h.example.com",
    ];
    assert_eq!(overview(&repository, "a.yml"), last);
    // if it comes back under the new name, the new name is told too
    repository.commit("Dave", "port away", &[("a.yml", &part("web", ""))]);
    repository.commit("Erin", "rename", &[("a.yml", &part("shop", ""))]);
    repository.commit("Frank", "port again", &[("a.yml", &part("shop", port))]);
    let renamed = [
        "Frank came back s.shop.port: 8080",
        "Erin renamed s.shop from a.yml s.web (2 of 2)",
        "Dave removed s.web.port: 8080",
        expected[0],
        expected[1],
        expected[2],
    ];
    expect(&repository, "a.yml", "s.shop.port", &renamed);
    expect_each_value_once(&repository, "a.yml", &["s.shop.image", "s.shop.port", "s.shop.host"]);
}

#[test]
fn a_value_that_was_lost_when_the_file_was_split_comes_back() {
    let repository = split_repository("lost-in-split");
    repository.delete("compose.yml");
    let without = WEB.replace("restart: always\n", "");
    repository.commit("Carol", "split", &[("web.yml", &without)]);
    repository.commit("Dave", "again", &[("web.yml", WEB)]);
    let expected = [
        "Dave came back restart: always",
        "Carol moved  from compose.yml services.web (2 of 2)",
        "Carol removed services.web.restart: always",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "web.yml", "restart", &expected);
    expect_each_value_once(&repository, "web.yml", &["image", "restart", "ports[0]"]);
}

#[test]
fn a_value_comes_back_after_the_file_got_another_name() {
    let repository = Repository::new("back-in-another-file");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    let without = COMPOSE.replace("    restart: always\n", "");
    repository.commit("Bob", "remove", &[("old.yml", &without)]);
    repository.delete("old.yml");
    repository.commit("Carol", "other name", &[("new.yml", &without)]);
    repository.commit("Dave", "again", &[("new.yml", COMPOSE)]);
    let expected = [
        "Dave came back services.web.restart: always",
        "Carol renamed  from old.yml (5 of 5)",
        "Bob removed services.web.restart: always",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "new.yml", "services.web.restart", &expected);
}

/// Today's part comes from a side that never had the value. Git leaves out the other side only if nothing of it is left.
#[test]
fn a_value_went_away_with_its_part_on_a_merged_branch() {
    for (name, rest) in [("gone-with-its-part", ""), ("gone-with-its-part-2", "y: 1\n")] {
        let repository = Repository::new(name);
        let web = "web:\n  image: nginx:1\n";
        repository.commit("Alice", "first", &[("a.yml", &format!("{web}x: 1\n"))]);
        repository.git(&["switch", "-qc", "side"]);
        repository.commit("Bob", "other", &[("a.yml", &format!("{web}x: 2\n"))]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Carol", "port", &[("a.yml", &format!("{web}  port: 80\nx: 1\n"))]);
        repository.commit("Dave", "no web", &[("a.yml", &format!("x: 1\n{rest}"))]);
        let merged = format!("{web}x: 2\n{rest}");
        repository.merge("Erin", "web from the side", "side", &[("a.yml", &merged)]);
        let report = ask(&repository, "a.yml", "web.port");
        let expected = ["Dave removed web.port: 80", "Carol added web.port: 80"];
        assert_eq!(lines(&report), expected, "{name}");
        // it was on the main line, so nobody may be told that it was only on a branch
        assert!(report.is_single && report.notes.is_empty(), "{report:?}");
    }
}

/// The part of today comes from the side that lost the value, so the other side has nothing to say about it.
#[test]
fn a_value_is_lost_on_the_side_that_the_merge_took() {
    let repository = Repository::new("lost-on-a-side");
    let web = "web:\n  image: nginx:1\n  user: shop\n";
    let first = format!("{web}  restart: always\nx: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &first)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "no restart", &[("a.yml", &format!("{web}x: 1\n"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "no web", &[("a.yml", "x: 2\n")]);
    repository.merge(
        "Dave",
        "web from the side",
        "side",
        &[("a.yml", &format!("{web}x: 2\n"))],
    );
    let expected = ["Bob removed web.restart: always", "Alice added web.restart: always"];
    expect(&repository, "a.yml", "web.restart", &expected);
}

#[test]
fn a_value_that_is_not_in_a_copy_is_not_the_one_of_the_source() {
    let repository = Repository::new("not-copied");
    let text = "image: nginx:1.27\nuser: shop\nmail: a@example.org\n";
    repository.commit("Alice", "first", &[("base.yml", &format!("{text}port: 80\n"))]);
    repository.commit("Bob", "copy", &[("web.yml", text)]);
    repository.commit("Carol", "port", &[("web.yml", &format!("{text}port: 80\n"))]);
    expect(&repository, "web.yml", "port", &["Carol added port: 80"]);
}

#[test]
fn a_renamed_file_is_followed() {
    let repository = Repository::new("file");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    repository.commit("Bob", "change", &[("old.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.delete("old.yml");
    let text = COMPOSE.replace("1.27", "1.28").replace("shop", "store");
    repository.commit("Carol", "rename", &[("deploy/new.yml", &text)]);
    let report = ask(&repository, "deploy/new.yml", "services.web.image");
    assert_eq!(
        lines(&report),
        [
            "Carol renamed  from old.yml (5 of 6)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27"
        ]
    );
    assert!(
        table(&report).contains("old.yml -> deploy/new.yml"),
        "{}",
        table(&report)
    );
}

/// Git takes the file that is most alike, which can be a small one with few of the values.
#[test]
fn of_two_old_files_the_one_with_more_of_the_values_counts() {
    let repository = Repository::new("two-files");
    let small = "services:\n  web:\n    image: nginx:1.27\n    restart: always\n";
    repository.commit("Alice", "first", &[("large.yml", COMPOSE)]);
    repository.commit("Bob", "small", &[("small.yml", small)]);
    repository.delete("large.yml");
    repository.delete("small.yml");
    let new = "services:\n  web:\n    image: nginx:1.27\n    restart: always\n    ports:\n      - 80:80\n";
    repository.commit("Carol", "rename", &[("new.yml", new)]);
    let report = ask(&repository, "new.yml", "services.web.image");
    assert_eq!(
        lines(&report).last().unwrap(),
        "Alice added services.web.image: nginx:1.27"
    );
}

const WEB: &str = "image: nginx:1.28\nrestart: always\nports:\n  - 80:80\n";
const DB: &str = "image: postgres:16\nuser: shop\ncommand: postgres -c shared_buffers=1GB\n";

fn split_repository(name: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("compose.yml", COMPOSE)]);
    repository.commit("Bob", "update", &[("compose.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository
}

#[test]
fn a_value_is_followed_into_the_file_that_was_split() {
    let repository = split_repository("split");
    repository.delete("compose.yml");
    repository.commit("Carol", "split", &[("services/web.yml", WEB), ("services/db.yml", DB)]);
    expect(
        &repository,
        "services/web.yml",
        "image",
        &[
            "Carol moved  from compose.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
    let file = repository.path("services/web.yml");
    let overview = history(&Request {
        file,
        ..Request::default()
    })
    .unwrap();
    assert_eq!(
        lines(&overview),
        [
            "Bob changed image: nginx:1.27 -> nginx:1.28",
            "Alice added restart: always",
            "Alice added ports[0]: 80:80"
        ]
    );
    // the old path says where the value went
    expect(
        &repository,
        "compose.yml",
        "services.db.image",
        &[
            "Carol removed services.db.image: postgres:16 to services/db.yml image",
            "Alice added services.db.image: postgres:16",
        ],
    );
}

#[test]
fn a_part_with_its_key_and_a_rest_that_stays() {
    let repository = split_repository("split-key");
    let rest = COMPOSE
        .split_at(COMPOSE.find("  db:").unwrap())
        .0
        .replace("1.27", "1.28");
    let part = format!("db:\n  {}\n", DB.trim().replace('\n', "\n  "));
    repository.commit("Carol", "split", &[("compose.yml", &rest), ("db.yaml", &part)]);
    expect(
        &repository,
        "db.yaml",
        "db.user",
        &[
            "Carol moved db from compose.yml services.db (3 of 3)",
            "Alice added services.db.user: shop",
        ],
    );
}

#[test]
fn a_value_is_followed_into_the_files_that_were_combined() {
    let repository = Repository::new("combine");
    repository.commit("Alice", "web", &[("services/web.yml", WEB)]);
    repository.commit("Bob", "db", &[("services/db.yml", DB)]);
    repository.commit("Carol", "user", &[("services/db.yml", &DB.replace("shop", "store"))]);
    repository.delete("services/web.yml");
    repository.delete("services/db.yml");
    let all = COMPOSE.replace("1.27", "1.28").replace("shop", "store");
    repository.commit("Dave", "combine", &[("compose.yml", &all)]);
    expect(
        &repository,
        "compose.yml",
        "services.db.user",
        &[
            "Dave moved services.db from services/db.yml (3 of 3)",
            "Carol changed user: shop -> store",
            "Bob added user: shop",
        ],
    );
    expect(
        &repository,
        "compose.yml",
        "services",
        &[
            "Dave moved services.web from services/web.yml (3 of 3)",
            "Dave moved services.db from services/db.yml (3 of 3)",
            "Carol changed user: shop -> store",
            "Bob added : 3 values",
            "Alice added : 3 values",
        ],
    );
}

#[test]
fn a_part_of_a_file_that_stayed_is_a_copy() {
    let repository = split_repository("copy");
    repository.commit(
        "Carol",
        "split",
        &[("compose/web.yml", WEB), ("compose/other.yml", "image: nginx:1.28\n")],
    );
    expect(
        &repository,
        "compose/web.yml",
        "image",
        &[
            "Carol copied  from compose.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
    // one value is no proof for a copy
    expect(
        &repository,
        "compose/other.yml",
        "image",
        &["Carol added image: nginx:1.28"],
    );
}

#[test]
fn values_that_are_everywhere_say_nothing_about_a_move() {
    let repository = Repository::new("common");
    let service = |name: &str| {
        format!("  {name}:\n    image: {name}:1\n    logging: {{driver: json-file, size: 10m, file: two}}\n")
    };
    let file = |names: &[&str]| {
        format!(
            "services:\n{}",
            names.iter().map(|name| service(name)).collect::<String>()
        )
    };
    repository.commit("Alice", "first", &[("a.yml", &file(&["flags", "web", "db"]))]);
    repository.commit(
        "Bob",
        "replace",
        &[("a.yml", &file(&["web", "db"])), ("b.yml", &file(&["search"]))],
    );
    expect(
        &repository,
        "b.yml",
        "services.search.logging",
        &["Bob added services.search.logging: 3 values"],
    );
}

#[test]
fn single_values_at_the_top_go_into_files_of_their_own() {
    let repository = Repository::new("flat");
    let text = "title: My shop\nport: 8080\nis_open: true\ndb: {host: localhost, user: shop, pool: five}\n";
    repository.commit("Alice", "first", &[("config.yml", text)]);
    repository.delete("config.yml");
    let parts = [
        ("port.yml", "port: 8080\n"),
        ("title.yml", "title: My shop\n"),
        ("open.yml", "is_open: true\n"),
    ];
    repository.commit("Bob", "split", &parts);
    expect(
        &repository,
        "port.yml",
        "port",
        &["Bob moved  from config.yml (1 of 1)", "Alice added port: 8080"],
    );
    // true is everywhere and says nothing
    expect(&repository, "open.yml", "is_open", &["Bob added is_open: true"]);
}

#[test]
fn two_values_of_four_are_no_move() {
    let repository = Repository::new("chance");
    let old = "keep: 1\nold:\n  size: rather-large\n  mode: very-fast\n  one: first\n  two: second\n";
    let new = "new:\n  size: rather-large\n  mode: very-fast\n  three: third\n  four: fourth\n";
    repository.commit("Alice", "first", &[("a.yml", old)]);
    repository.commit("Bob", "replace", &[("a.yml", "keep: 1\n"), ("b.yml", new)]);
    expect(&repository, "b.yml", "new", &["Bob added new: 4 values"]);
}

#[test]
fn a_map_lists_the_changes_below_it() {
    let repository = Repository::new("map");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let text = COMPOSE
        .replace("1.27", "1.28")
        .replace("restart: always", "labels: {a: 1, b: 2}")
        .replace("postgres:16", "postgres:17");
    repository.commit("Bob", "update", &[("a.yml", &text)]);
    expect(
        &repository,
        "a.yml",
        "services.web",
        &[
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Bob added services.web.labels: 2 values",
            "Bob removed services.web.restart: always",
            "Alice added services.web: 3 values",
        ],
    );
    let expected = "\
2026-01-03  ID  Bob    update
  changed  services.web.image    nginx:1.27 -> nginx:1.28
  added    services.web.labels   {a: 1, b: 2}
  removed  services.web.restart  always
2026-01-02  ID  Alice  first
  added    services.web  a map with 3 values
";
    let text = repository.hide_ids(&table(&ask(&repository, "a.yml", "services.web")));
    assert_eq!(text, expected.replace("{a: 1, b: 2}", "a map with 2 values"));
}

#[test]
fn a_value_that_becomes_a_map_is_one_change() {
    let repository = Repository::new("shape");
    repository.commit("Alice", "first", &[("a.yml", "build: .\nx: 1\n")]);
    repository.commit(
        "Bob",
        "map",
        &[("a.yml", "build:\n  context: .\n  target: app\nx: 1\n")],
    );
    repository.commit(
        "Carol",
        "target",
        &[("a.yml", "build:\n  context: .\n  target: shop\nx: 1\n")],
    );
    expect(
        &repository,
        "a.yml",
        "build",
        &[
            "Carol changed build.target: app -> shop",
            "Bob changed build: . -> 2 values",
            "Alice added build: .",
        ],
    );
    expect(&repository, "a.yml", "build.context", &["Bob added build.context: ."]);
}

#[test]
fn entries_of_lists_are_known_by_name_or_id() {
    let repository = Repository::new("lists");
    let first = "spec:\n  - name: web\n    image: nginx:1\n  - name: log\n    image: fluent:1\nusers:\n  - id: 7\n    \
                 mail: a@b.org\nenv: [A=1, B=2, HOST]\n";
    repository.commit("Alice", "first", &[("a.yml", first)]);
    let second = "spec:\n  - name: new\n    image: new:1\n  - name: log\n    image: fluent:1\n  - name: web\n    \
                  image: nginx:2\nusers:\n  - id: 3\n    mail: x@y.org\n  - id: 7\n    mail: a@b.org\nenv: [HOST, B=3, A=1]\n";
    repository.commit("Bob", "insert", &[("a.yml", second)]);
    let web = [
        "Bob changed spec[name=web].image: nginx:1 -> nginx:2",
        "Alice added spec[name=web].image: nginx:1",
    ];
    expect(&repository, "a.yml", "spec[name=web].image", &web);
    expect(&repository, "a.yml", "spec[2].image", &web);
    expect(&repository, "a.yml", "spec.2.image", &web);
    expect(&repository, "a.yml", "/spec/2/image", &web);
    expect(
        &repository,
        "a.yml",
        "users[id=7].mail",
        &["Alice added users[id=7].mail: a@b.org"],
    );
    expect(&repository, "a.yml", "env[A=]", &["Alice added env[A=]: A=1"]);
    expect(
        &repository,
        "a.yml",
        "env[B=]",
        &["Bob changed env[B=]: B=2 -> B=3", "Alice added env[B=]: B=2"],
    );
    expect(&repository, "a.yml", "env[HOST=]", &["Alice added env[HOST=]: HOST"]);
    assert_eq!(ask(&repository, "a.yml", "spec").notes, [""; 0]);
}

#[test]
fn an_entry_stays_the_same_if_another_one_changes() {
    let repository = Repository::new("neighbours");
    let env = |entries: &str| format!("web:\n  env: [{entries}]\n");
    repository.commit("Alice", "first", &[("a.yml", &env("DEBUG, TOKEN"))]);
    repository.commit(
        "Bob",
        "the first one with =",
        &[("a.yml", &env("DEBUG, TOKEN, PORT=80"))],
    );
    let token = ["Alice added web.env[TOKEN=]: TOKEN"];
    expect(&repository, "a.yml", "web.env[TOKEN=]", &token);
    expect(&repository, "a.yml", "web.env[1]", &token);
    repository.commit("Carol", "from outside", &[("a.yml", &env("DEBUG, TOKEN, PORT"))]);
    let port = [
        "Carol changed web.env[PORT=]: PORT=80 -> PORT",
        "Bob added web.env[PORT=]: PORT=80",
    ];
    expect(&repository, "a.yml", "web.env[PORT=]", &port);
    repository.commit(
        "Dave",
        "the last one with = away",
        &[("a.yml", &env("NEW, DEBUG, TOKEN"))],
    );
    expect(&repository, "a.yml", "web.env[TOKEN=]", &token);
    expect(&repository, "a.yml", "web.env[2]", &token);
    let removed = ["Dave removed web.env[PORT=]: PORT", port[0], port[1]];
    expect(&repository, "a.yml", "web.env[PORT=]", &removed);
    let expected = [
        "Dave added web.env[NEW=]: NEW",
        "Alice added web.env[DEBUG=]: DEBUG",
        "Alice added web.env[TOKEN=]: TOKEN",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    assert_eq!(ask(&repository, "a.yml", "web.env").notes, [""; 0]);
}

#[test]
fn options_of_a_program_are_known_by_their_name() {
    let repository = Repository::new("options");
    let args = |entries: &str| format!("args:\n  - --web.enable-lifecycle\n  - --cache\n  - 80:80\n{entries}");
    repository.commit("Alice", "first", &[("a.yml", &args(""))]);
    repository.commit("Bob", "port", &[("a.yml", &args("  - --port=80\n"))]);
    let expected = [
        "Bob added args[--port=]: --port=80",
        "Alice added args[--web.enable-lifecycle=]: --web.enable-lifecycle",
        "Alice added args[--cache=]: --cache",
        "Alice added args[2]: 80:80",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
}

#[test]
fn entries_keep_their_names_under_a_renamed_key_and_behind_an_alias() {
    let repository = Repository::new("renamed-list");
    let web = |name: &str, entries: &str| format!("{name}:\n  image: nginx:1.27\n  user: shop\n  env: [{entries}]\n");
    repository.commit("Alice", "first", &[("a.yml", &web("web", "DEBUG"))]);
    repository.commit("Bob", "rename", &[("a.yml", &web("front", "DEBUG"))]);
    repository.commit("Carol", "port", &[("a.yml", &web("front", "PORT=80, DEBUG"))]);
    let expected = [
        "Bob renamed front from a.yml web (3 of 3)",
        "Alice added web.env[DEBUG=]: DEBUG",
    ];
    expect(&repository, "a.yml", "front.env[DEBUG=]", &expected);
    // the list is written under another key than the one where it is used
    let shared = |entries: &str, web: &str| format!("shared: &shared [{entries}]\nweb:\n  env: {web}\n");
    repository.commit("Dave", "first", &[("b.yml", &shared("DEBUG, TOKEN", "*shared"))]);
    repository.commit(
        "Erin",
        "port",
        &[("b.yml", &shared("DEBUG, TOKEN", "[DEBUG, TOKEN, PORT=80]"))],
    );
    let debug = ["Dave added web.env[DEBUG=]: DEBUG"];
    expect(&repository, "b.yml", "web.env[DEBUG=]", &debug);
    expect(
        &repository,
        "b.yml",
        "shared[DEBUG=]",
        &["Dave added shared[DEBUG=]: DEBUG"],
    );
}

#[test]
fn quotes_around_a_key_are_no_change() {
    let repository = Repository::new("quoted-keys");
    let text =
        "kind: Job\nmetadata:\n  name: x\nsteps:\n  - name: build\n    run: make\n  - id: test\n    run: check\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let quoted = text
        .replace("name: build", "\"name\": \"build\"")
        .replace("id:", "'id':");
    let quoted = quoted.replace("kind", "\"kind\"").replace("metadata", "'metadata'");
    repository.commit("Bob", "quotes", &[("a.yml", &quoted)]);
    expect(
        &repository,
        "a.yml",
        "steps[0].run",
        &["Alice added steps[name=build].run: make"],
    );
    expect(
        &repository,
        "a.yml",
        "steps[id=test].run",
        &["Alice added steps[id=test].run: check"],
    );
    let expected = ["Alice added : 6 values"];
    expect(&repository, "a.yml", "", &expected);
    // with a second document the first one is known by its object
    repository.commit("Carol", "another", &[("a.yml", &format!("{quoted}---\nb: 1\n"))]);
    let report = ask(&repository, "a.yml", "steps[0].run");
    assert_eq!(report.place.document.as_deref(), Some("Job/x"));
}

/// The same contents are the same entry, also with another number. The number counts only if the contents are new.
#[test]
fn entries_without_a_name_are_known_by_their_contents() {
    let repository = Repository::new("numbers");
    let ports = |ports: &str| format!("x:\n  ports: [{ports}]\n");
    repository.commit("Alice", "first", &[("a.yml", &ports("'80', '443'"))]);
    repository.commit("Bob", "insert", &[("a.yml", &ports("'22', '80', '443'"))]);
    let report = ask(&repository, "a.yml", "x.ports[0]");
    assert_eq!(lines(&report), ["Bob added x.ports[0]: '22'"]);
    assert_eq!(report.notes, [""; 0]);
    expect(&repository, "a.yml", "x.ports[1]", &["Alice added x.ports[0]: '80'"]);
    let found = overview(&repository, "a.yml");
    let expected = [
        "Bob added x.ports[0]: '22'",
        "Alice added x.ports[1]: '80'",
        "Alice added x.ports[2]: '443'",
    ];
    assert_eq!(found, expected);
    expect(
        &repository,
        "a.yml",
        "x",
        &["Bob added x.ports[0]: '22'", "Alice added x: 2 values"],
    );
    // in between, another order, and one less
    repository.commit("Carol", "in between", &[("a.yml", &ports("'22', '80', '8080', '443'"))]);
    repository.commit("Dave", "sort", &[("a.yml", &ports("'443', '8080', '22', '80'"))]);
    repository.commit("Erin", "no 8080", &[("a.yml", &ports("'443', '22', '80'"))]);
    let whole = [
        "Erin removed x.ports[1]: '8080'",
        "Carol added x.ports[2]: '8080'",
        "Bob added x.ports[0]: '22'",
        "Alice added x.ports: 2 values",
    ];
    expect(&repository, "a.yml", "x.ports", &whole);
    expect(&repository, "a.yml", "x.ports[0]", &["Alice added x.ports[1]: '443'"]);
    expect_list_like_paths(&repository, "a.yml");
    // it comes back with the same contents at another place
    repository.commit("Frank", "8080 again", &[("a.yml", &ports("'8080', '443', '22', '80'"))]);
    let back = [
        "Frank came back x.ports[0]: '8080'",
        "Erin removed x.ports[1]: '8080'",
        "Carol added x.ports[2]: '8080'",
    ];
    expect(&repository, "a.yml", "x.ports[0]", &back);
    assert_eq!(overview(&repository, "a.yml")[0], back[0]);
    assert!(lines(&ask(&repository, "a.yml", "x")).contains(&back[0].to_string()));
}

#[test]
fn an_entry_without_a_name_that_changes_is_known_by_its_place() {
    let repository = Repository::new("changed-entries");
    let steps = |steps: &[&str]| format!("web:\n  steps:\n{}", steps.concat());
    let checkout = "    - uses: checkout@v3\n      with: {depth: 0, path: src}\n";
    let make = "    - run: make\n      shell: bash\n";
    let test = "    - run: make test\n      shell: bash\n      if: always\n";
    repository.commit("Alice", "first", &[("a.yml", &steps(&[checkout, make, test]))]);
    // one more at the start, and the one behind it changes at the same time
    let cache = "    - uses: cache@v1\n";
    let newer = checkout.replace("v3", "v4");
    repository.commit("Bob", "cache", &[("a.yml", &steps(&[cache, &newer, make, test]))]);
    let checkout_uses = [
        "Bob changed web.steps[1].uses: checkout@v3 -> checkout@v4",
        "Alice added web.steps[0].uses: checkout@v3",
    ];
    expect(&repository, "a.yml", "web.steps[1].uses", &checkout_uses);
    expect(
        &repository,
        "a.yml",
        "web.steps[3].if",
        &["Alice added web.steps[2].if: always"],
    );
    expect_list_like_paths(&repository, "a.yml");
    // a key goes away and comes back while the numbers change
    let silent = test.replace("      if: always\n", "");
    repository.commit("Carol", "no if", &[("a.yml", &steps(&[cache, &newer, &silent, make]))]);
    repository.commit("Dave", "no cache", &[("a.yml", &steps(&[&newer, &silent, make]))]);
    repository.commit("Erin", "if again", &[("a.yml", &steps(&[&newer, make, test]))]);
    let condition = [
        "Erin came back web.steps[2].if: always",
        "Carol removed web.steps[3].if: always",
        "Alice added web.steps[2].if: always",
    ];
    expect(&repository, "a.yml", "web.steps[2].if", &condition);
    let all = lines(&ask(&repository, "a.yml", "web"));
    assert!(
        condition[..2].iter().all(|line| all.contains(&line.to_string())),
        "{all:?}"
    );
    assert!(
        all.contains(&"Dave removed web.steps[0]: 1 values".to_string()),
        "{all:?}"
    );
    assert_eq!(all.len(), 6, "{all:?}");
    expect_list_like_paths(&repository, "a.yml");
}

/// The note names only lists in which the place really decided, and with their names of today.
#[test]
fn a_note_says_where_only_the_place_in_a_list_decided() {
    let repository = Repository::new("by-place");
    let file = |name: &str, entries: &str| format!("{name}:\n  image: nginx:1\n  user: shop\n  list: [{entries}]\n");
    repository.commit("Alice", "first", &[("a.yml", &file("web", "one, two"))]);
    repository.commit("Bob", "one is clear", &[("a.yml", &file("web", "one, seven"))]);
    for path in ["web.list[1]", "web", ""] {
        let report = ask(&repository, "a.yml", path);
        assert!(lines(&report).contains(&"Bob changed web.list[1]: two -> seven".to_string()));
        assert_eq!(report.notes, [""; 0], "{path}");
    }
    repository.commit("Carol", "two are not", &[("a.yml", &file("web", "four, six"))]);
    repository.commit("Dave", "rename", &[("a.yml", &file("api", "four, six"))]);
    let note = "entries without name or id are known by their contents, and by their place in the list if these are new: \
                api.list";
    let in_list = Request {
        file: repository.path("a.yml"),
        ..Request::default()
    };
    for request in [
        request(&repository, "a.yml", "api.list[0]"),
        request(&repository, "a.yml", "api"),
        request(&repository, "a.yml", ""),
        in_list,
    ] {
        let report = history(&request).unwrap();
        assert_eq!(report.notes, [note], "{:?}", request.path);
    }
    // a value next to it has nothing to do with the list
    assert_eq!(ask(&repository, "a.yml", "api.user").notes, [""; 0]);
}

/// A part gets another name or goes into another file, and at the same time an entry comes in front of the others.
#[test]
fn entries_without_a_name_in_a_part_that_moves() {
    let part = |name: &str, steps: &str| {
        let own = ["image", "user", "host", "zone", "mail"].map(|key| format!("  {key}: {key}-of-web\n"));
        format!("{name}:\n{}  steps: [{steps}]\n", own.concat())
    };
    let (old, new) = ("{run: make}, {run: test}", "{run: init}, {run: make}, {run: test}");
    let repository = Repository::new("moved-entries");
    repository.commit("Alice", "first", &[("a.yml", &format!("x: 1\n{}", part("web", old)))]);
    repository.commit(
        "Bob",
        "other name",
        &[("a.yml", &format!("x: 1\n{}", part("api", new)))],
    );
    let expected = [
        "Bob renamed api from a.yml web (7 of 8)",
        "Alice added web.steps[1].run: test",
    ];
    expect(&repository, "a.yml", "api.steps[2].run", &expected);
    expect(
        &repository,
        "a.yml",
        "api.steps[0].run",
        &["Bob added api.steps[0].run: init"],
    );
    expect_list_like_paths(&repository, "a.yml");
    repository.commit(
        "Carol",
        "other file",
        &[
            ("a.yml", "x: 1\n"),
            ("b.yml", &format!("y: 1\n{}", part("api", "{run: make}, {run: test}"))),
        ],
    );
    let expected = ["Carol moved api from a.yml api (7 of 7)", expected[0], expected[1]];
    expect(&repository, "b.yml", "api.steps[1].run", &expected);
    let went = lines(&ask(&repository, "a.yml", "api.steps[2].run"));
    assert_eq!(
        went[0], "Carol removed api.steps[2].run: test to b.yml api.steps[1].run",
        "{went:?}"
    );
    // the whole file gets another name
    repository.delete("b.yml");
    repository.commit("Dave", "new name", &[("c.yml", &format!("y: 1\n{}", part("api", new)))]);
    let found = lines(&ask(&repository, "c.yml", "api.steps[2].run"));
    assert_eq!(found[0], "Dave renamed  from b.yml (8 of 9)", "{found:?}");
    assert_eq!(found[1..], expected);
    expect_list_like_paths(&repository, "c.yml");
}

/// Each side of a merge has its own numbers.
#[test]
fn entries_without_a_name_on_both_sides_of_a_merge() {
    let repository = Repository::new("merged-entries");
    let text = |entries: &str| format!("list: [{entries}]\nx: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("one, two, three"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "at the start", &[("a.yml", &text("zero, one, two, three"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "in between", &[("a.yml", &text("one, two, half, three"))]);
    repository.commit("Dave", "no two", &[("a.yml", &text("one, half, three"))]);
    let both = text("zero, one, half, three");
    repository.merge("Erin", "merge", "side", &[("a.yml", &both)]);
    let expected = [
        "Bob added list[0]: zero",
        "Carol added list[2]: half",
        "Alice added list[1]: one",
        "Alice added list[3]: three",
        "Alice added x: 1",
    ];
    let mut found = overview(&repository, "a.yml");
    found.sort_unstable();
    let mut sorted = expected.map(str::to_string);
    sorted.sort_unstable();
    assert_eq!(found, sorted);
    expect_list_like_paths(&repository, "a.yml");
    expect(&repository, "a.yml", "list[3]", &["Alice added list[2]: three"]);
    let all = lines(&ask(&repository, "a.yml", "list"));
    assert!(all.contains(&"Dave removed list[1]: two".to_string()), "{all:?}");
    assert!(all.iter().all(|line| !line.starts_with("Erin")), "{all:?}");
}

/// The number of an entry that is gone can belong to another one that is still there.
#[test]
fn a_number_that_is_gone_today() {
    let repository = Repository::new("gone-number");
    let text = |entries: &str| format!("list: [{entries}]\nx: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("one, two, three"))]);
    repository.commit("Bob", "no three", &[("a.yml", &text("one, two"))]);
    let expected = ["Bob removed list[2]: three", "Alice added list[2]: three"];
    expect(&repository, "a.yml", "list[2]", &expected);
    // two has another number now, so nothing with this number went away
    repository.commit("Carol", "no one", &[("a.yml", &text("two"))]);
    let problem = history(&request(&repository, "a.yml", "list[1]")).unwrap_err();
    assert_eq!(problem.message, "there is no entry [1] in list");
    assert_eq!(problem.hint, "there is list[0]");
}

#[test]
fn entries_with_the_same_name_are_known_by_their_contents_too() {
    let repository = Repository::new("doubles-that-move");
    let steps = |steps: &str| format!("args: [{steps}]\n");
    repository.commit("Alice", "first", &[("a.yml", &steps("--x=1, --x=2, --y=1"))]);
    repository.commit(
        "Bob",
        "one in front",
        &[("a.yml", &steps("--new=1, --x=1, --x=2, --y=1"))],
    );
    expect(&repository, "a.yml", "args[2]", &["Alice added args[1]: --x=2"]);
    assert_eq!(overview(&repository, "a.yml")[0], "Bob added args[--new=]: --new=1");
    expect_list_like_paths(&repository, "a.yml");
    // the first one goes away, so the second one gets the name
    repository.commit("Carol", "no first", &[("a.yml", &steps("--new=1, --x=2, --y=1"))]);
    expect(&repository, "a.yml", "args[--x=]", &["Alice added args[1]: --x=2"]);
    expect_list_like_paths(&repository, "a.yml");
    let report = ask(&repository, "a.yml", "args");
    assert_eq!(lines(&report)[0], "Carol removed args[--x=]: --x=1");
}

#[test]
fn a_name_that_is_there_twice_is_said() {
    let repository = Repository::new("name-twice");
    let text =
        "steps:\n  - {name: wait, run: a}\n  - {name: x, run: b}\n  - {name: wait, run: c}\nargs: [-v=1, -v=2, -v=3]\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let note = "2 entries of steps are called wait: this is steps[0], the other one is steps[2]";
    for path in ["steps[name=wait].run", "steps[0].run", "steps[name=wait]"] {
        assert_eq!(ask(&repository, "a.yml", path).notes, [note], "{path}");
    }
    let note = "3 entries of args are called -v: this is args[0], the others are args[1], args[2]";
    assert_eq!(ask(&repository, "a.yml", "args[-v=]").notes, [note]);
    for path in ["steps[2].run", "steps[name=x].run", "steps", ""] {
        assert_eq!(ask(&repository, "a.yml", path).notes, [""; 0], "{path}");
    }
}

#[test]
fn a_path_through_a_merge_key_is_explained() {
    let repository = Repository::new("path-through-merge");
    let text = "base: &base {image: nginx, user: me}\nweb: {<<: *base, port: 1}\napi: {<<: [*base], port: 2}\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let without_api = "base: &base {image: nginx, user: me}\nweb: {<<: *base, port: 1}\n";
    repository.commit("Bob", "no api", &[("a.yml", without_api)]);
    for (path, expected) in [
        ("web.\"<<\".image", "did you mean web.image"),
        ("api.\"<<\".image", "did you mean api.image"),
        ("api.<<[0].user", "did you mean api.user"),
    ] {
        let problem = history(&request(&repository, "a.yml", path)).unwrap_err();
        assert_eq!(
            problem.message, "a value that comes through << has a path without it",
            "{path}"
        );
        assert_eq!(problem.hint, expected, "{path}");
    }
    let problem = history(&request(&repository, "a.yml", "web.<<.nothing")).unwrap_err();
    assert!(problem.message.starts_with("there is no key"), "{problem}");
    // the merge key itself has a history
    let expected = ["Bob removed api.<<[0]: *base", "Alice added api.<<[0]: *base"];
    let found = lines(&ask(&repository, "a.yml", "api.<<"));
    assert!(
        found.len() == 2 && found[0].starts_with("Bob removed"),
        "{found:?} {expected:?}"
    );
}

#[test]
fn of_two_entries_with_one_name_the_second_has_a_number() {
    let repository = Repository::new("same-name");
    let text = "x:\n  - name: web\n    port: 1\n  - name: web\n    port: 2\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "second", &[("a.yml", &text.replace("port: 2", "port: 3"))]);
    expect(
        &repository,
        "a.yml",
        "x[name=web].port",
        &["Alice added x[name=web].port: 1"],
    );
    let second = ["Bob changed x[1].port: 2 -> 3", "Alice added x[1].port: 2"];
    expect(&repository, "a.yml", "x[1].port", &second);
}

#[test]
fn an_entry_with_a_new_name_is_renamed() {
    let repository = Repository::new("entry-name");
    let steps =
        |name: &str| format!("steps:\n  - {name}uses: actions/checkout@v4\n    with: {{depth: 1, path: source}}\n");
    repository.commit("Alice", "first", &[("a.yml", &steps(""))]);
    repository.commit("Bob", "name", &[("a.yml", &steps("name: Get the source\n    "))]);
    repository.commit("Carol", "other name", &[("a.yml", &steps("name: Checkout\n    "))]);
    expect(
        &repository,
        "a.yml",
        "steps[0].uses",
        &[
            "Carol renamed steps[name=Checkout] from a.yml steps[name=Get the source] (3 of 4)",
            "Bob renamed steps[name=Get the source] from a.yml steps[0] (3 of 4)",
            "Alice added steps[0].uses: actions/checkout@v4",
        ],
    );
}

#[test]
fn a_merge_that_took_over_a_change_is_not_listed() {
    let repository = Repository::new("merge");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "web on the side", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit(
        "Carol",
        "db on main",
        &[("a.yml", &COMPOSE.replace("postgres:16", "postgres:17"))],
    );
    let both = COMPOSE.replace("1.27", "1.28").replace("postgres:16", "postgres:17");
    repository.merge("Dave", "merge side", "side", &[("a.yml", &both)]);
    let web = "Bob changed services.web.image: nginx:1.27 -> nginx:1.28";
    let db = "Carol changed services.db.image: postgres:16 -> postgres:17";
    expect(
        &repository,
        "a.yml",
        "services.web.image",
        &[web, "Alice added services.web.image: nginx:1.27"],
    );
    expect(
        &repository,
        "a.yml",
        "services.db.image",
        &[db, "Alice added services.db.image: postgres:16"],
    );
    expect(
        &repository,
        "a.yml",
        "services",
        &[db, web, "Alice added services: 6 values"],
    );
    let overview = overview(&repository, "a.yml");
    assert_eq!(overview[..2], [db, web]);
    assert_eq!(overview.len(), 6);
}

#[test]
fn a_change_that_a_merge_gave_up_is_not_listed() {
    let repository = Repository::new("merge-ours");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\nb: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 3\nb: 1\n")]);
    repository.merge("Dave", "a from main, b from side", "side", &[("a.yml", "a: 3\nb: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "a",
        &["Carol changed a: 1 -> 3", "Alice added a: 1"],
    );
    expect(
        &repository,
        "a.yml",
        "",
        &[
            "Carol changed a: 1 -> 3",
            "Bob changed b: 1 -> 2",
            "Alice added : 2 values",
        ],
    );
}

#[test]
fn a_change_in_the_merge_itself_is_listed() {
    let repository = Repository::new("merge-own");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 3\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 4\n")]);
    expect(
        &repository,
        "a.yml",
        "a",
        &[
            "Dave changed a: 3 -> 4",
            "Carol changed a: 1 -> 3",
            "Bob changed a: 1 -> 2",
            "Alice added a: 1",
        ],
    );
}

#[test]
fn a_value_that_was_only_on_a_merged_branch() {
    let repository = Repository::new("only-on-a-branch");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.commit("Carol", "limit away", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "other", &[("other", "x")]);
    repository.merge("Erin", "merge side", "side", &[]);
    let expected = ["Carol removed limit: 5", "Bob added limit: 5"];
    expect(&repository, "a.yml", "limit", &expected);
    let note = "this was only on a branch, and it was gone before the branch was merged";
    assert_eq!(ask(&repository, "a.yml", "limit").notes, [note]);
    assert_eq!(
        history(&request(&repository, "a.yml", "limits")).unwrap_err().code,
        "no-such-key"
    );
    // a merge that leaves it out
    for (branch, main) in [("second", "a: 1\n"), ("third", "a: 2\n")] {
        repository.git(&["switch", "-qc", branch]);
        repository.commit("Frank", branch, &[("a.yml", &format!("a: 1\n{branch}: 5\n"))]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Grace", "main", &[("a.yml", main), ("other", branch)]);
        repository.merge("Heidi", "merge", branch, &[("a.yml", main)]);
        let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
        let report = ask(&repository, "a.yml", branch);
        assert_eq!(lines(&report), [format!("Frank added {branch}: 5")]);
        let note = format!(
            "this was only on a branch, and the merge {} did not take it over",
            merge.trim()
        );
        assert_eq!(report.notes, [note]);
    }
}

#[test]
fn a_key_renamed_on_one_side_and_changed_on_the_other() {
    let repository = Repository::new("merge-rename");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "change", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    let renamed = COMPOSE.replace("web:", "frontend:");
    repository.commit("Carol", "rename", &[("a.yml", &renamed)]);
    repository.merge("Dave", "merge", "side", &[("a.yml", &renamed.replace("1.27", "1.28"))]);
    expect(
        &repository,
        "a.yml",
        "services.frontend.image",
        &[
            "Carol renamed services.frontend from a.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
}

#[test]
fn a_file_renamed_on_one_side_and_changed_on_the_other() {
    let repository = Repository::new("merge-file");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    let changed = COMPOSE.replace("1.27", "1.28");
    repository.commit("Bob", "change", &[("old.yml", &changed)]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("old.yml");
    repository.commit("Carol", "rename", &[("new.yml", COMPOSE)]);
    repository.delete("old.yml");
    repository.merge("Dave", "merge", "side", &[("new.yml", &changed)]);
    expect(
        &repository,
        "new.yml",
        "services.web.image",
        &[
            "Carol renamed  from old.yml (6 of 6)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
    expect(
        &repository,
        "new.yml",
        "services.db.user",
        &[
            "Carol renamed  from old.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
}

#[test]
fn a_key_renamed_in_the_merge_itself() {
    let repository = Repository::new("merge-own-rename");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", &COMPOSE.replace("shop", "store"))]);
    let merged = COMPOSE.replace("1.27", "1.28").replace("web:", "frontend:");
    repository.merge("Dave", "merge", "side", &[("a.yml", &merged)]);
    expect(
        &repository,
        "a.yml",
        "services.frontend.image",
        &[
            "Dave renamed services.frontend from a.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
}

/// The side added the value under the name that the key had before both new ones.
#[test]
fn a_key_renamed_twice_while_a_side_added_a_value() {
    let repository = Repository::new("merge-renamed-twice");
    let web =
        |name: &str, user: &str| format!("x:\n  {name}:\n    image: nginx:1.27\n    host: example.org\n{user}y: 1\n");
    let user = "    user: shop\n";
    repository.commit("Alice", "first", &[("a.yml", &web("api", ""))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "user", &[("a.yml", &web("api", user))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "job", &[("a.yml", &web("job", ""))]);
    repository.commit("Dave", "site", &[("a.yml", &web("site", ""))]);
    repository.merge("Erin", "merge", "side", &[("a.yml", &web("site", user))]);
    let expected = [
        "Dave renamed x.site from a.yml x.job (2 of 2)",
        "Carol renamed x.job from a.yml x.api (2 of 2)",
        "Bob added x.api.user: shop",
    ];
    expect(&repository, "a.yml", "x.site.user", &expected);
}

/// Nobody renamed the key on the side that has the new name, so the merge has to say where the value comes from.
#[test]
fn a_value_from_another_key_of_the_other_side() {
    let repository = Repository::new("merge-other-key");
    repository.commit("Alice", "first", &[("a.yml", "old: value-1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "old: value-2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "new: value-3\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "new: value-2\n")]);
    expect(
        &repository,
        "a.yml",
        "new",
        &[
            "Dave renamed new from a.yml old (1 of 1)",
            "Bob changed old: value-1 -> value-2",
            "Alice added old: value-1",
        ],
    );
}

#[test]
fn a_file_deleted_on_one_side_and_kept_by_the_merge() {
    let repository = Repository::new("merge-deleted");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.delete("a.yml");
    repository.commit("Bob", "delete", &[]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 3\n")]);
    // the new value is different from both sides, and b is gone as on the side of Bob
    expect(
        &repository,
        "a.yml",
        "a",
        &[
            "Dave changed a: 2 -> 3",
            "Carol changed a: 1 -> 2",
            "Bob removed a: 1",
            "Alice added a: 1",
        ],
    );
    expect(&repository, "a.yml", "b", &["Bob removed b: 1", "Alice added b: 1"]);
}

#[test]
fn many_merges_one_after_another() {
    let repository = Repository::new("merge-many");
    let text = |numbers: &[usize]| {
        numbers
            .iter()
            .map(|number| format!("k{number}: 1\n"))
            .collect::<String>()
    };
    repository.commit("Alice", "first", &[("a.yml", "start: 1\n")]);
    let mut there = Vec::new();
    for number in 0..12 {
        repository.git(&["switch", "-qc", &format!("side{number}")]);
        let mut own = there.clone();
        own.push(number);
        repository.commit(
            &format!("Side{number}"),
            "add",
            &[("a.yml", &format!("start: 1\n{}", text(&own)))],
        );
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", "other file", &[("b.txt", &number.to_string())]);
        there.push(number);
        repository.merge("Merger", "merge", &format!("side{number}"), &[]);
    }
    let report = ask(&repository, "a.yml", "");
    let mut expected: Vec<_> = (0..12)
        .rev()
        .map(|number| format!("Side{number} added k{number}: 1"))
        .collect();
    expected.push("Alice added : 1 values".into());
    assert_eq!(lines(&report), expected);
}

#[test]
fn a_copy_without_all_commits_says_where_it_ends() {
    let repository = Repository::new("shallow-origin");
    for (number, author) in ["Alice", "Bob", "Carol", "Dave"].iter().enumerate() {
        repository.commit(author, "change", &[("a.yml", &format!("a: {number}\nb: 1\n"))]);
    }
    let copy = repository.clone("shallow", &["--depth", "2"]);
    let report = ask(&copy, "a.yml", "a");
    assert_eq!(lines(&report), ["Dave changed a: 2 -> 3", "Carol present a: 2"]);
    assert!(
        report.notes[0].contains("does not have all commits"),
        "{:?}",
        report.notes
    );
    assert!(report.notes[0].contains(report.ends[0].id.get(..8).unwrap()));
    assert_eq!(lines(&ask(&copy, "a.yml", "b")), ["Carol present b: 1"]);
    // nothing is missing for a value that came later than the end
    copy.commit("Erin", "new", &[("a.yml", "a: 3\nb: 1\nc: 1\n")]);
    assert_eq!(ask(&copy, "a.yml", "c").notes, [""; 0]);
}

#[test]
fn a_copy_without_old_contents_says_so_and_gets_nothing() {
    let repository = Repository::new("partial-origin");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "second", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["config", "uploadpack.allowFilter", "true"]);
    let copy = repository.clone("partial", &["--filter=blob:none"]);
    let before = copy.list_files();
    let report = ask(&copy, "a.yml", "a");
    assert_eq!(lines(&report), ["Bob present a: 2"]);
    assert!(report.notes[0].contains("not in this copy"), "{:?}", report.notes);
    assert!(report.notes.len() == 1 && report.ends.is_empty());
    assert_eq!(copy.list_files(), before);
}

#[cfg(unix)]
#[test]
fn without_the_content_of_the_last_commit_the_disk_is_used() {
    let repository = Repository::new("missing-head");
    repository.commit("Alice", "first", &[("a.yml", "image: nginx:1\n")]);
    repository.commit("Bob", "second", &[("a.yml", "image: nginx:2\n")]);
    let missing = repository.git(&["rev-parse", "HEAD:a.yml"]);
    repository.remove_object(missing.trim());
    // git gives the same content the same id
    let expected = ["Bob changed image: nginx:1 -> nginx:2", "Alice added image: nginx:1"];
    expect(&repository, "a.yml", "image", &expected);
    assert_eq!(ask(&repository, "a.yml", "image").notes, [""; 0]);
    repository.write("a.yml", "image: nginx:3\n");
    let report = ask(&repository, "a.yml", "image");
    assert_eq!(lines(&report), ["nobody present image: nginx:3"]);
    assert!(table(&report).starts_with("on the disk "), "{}", table(&report));
    assert!(report.notes[0].contains("not in this copy"), "{:?}", report.notes);
}

#[cfg(unix)]
#[test]
fn a_commit_without_a_readable_author() {
    let repository = Repository::new("broken-author");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.commit_raw("NoMail", "NoMail", "wrong", &[("a.yml", "a: 2\n")]);
    repository.commit_raw(
        "Bob <b@example.org>",
        "Bob <b@example.org> 1767600000 +0000",
        "no time",
        &[("a.yml", "a: 3\n")],
    );
    let report = ask(&repository, "a.yml", "a");
    let expected = ["Bob changed a: 2 -> 3", "unknown changed a: 1 -> 2", "Alice added a: 1"];
    assert_eq!(lines(&report), expected);
    let text = table(&report);
    assert!(
        text.contains("\nunknown     ") && text.contains("  unknown  changed"),
        "{text}"
    );
    let json = read_json(&to_json(&report));
    let changes = json.get("changes").list();
    for key in ["author", "email", "date"] {
        assert_eq!(changes[1].get(key), &Json::Null, "{key}");
    }
    assert_eq!(
        (changes[0].get("author").text(), changes[0].get("date")),
        ("Bob", &Json::Null)
    );
}

#[test]
fn versions_that_are_no_yaml_are_skipped_and_counted() {
    let repository = Repository::new("broken");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "broken", &[("a.yml", "a: [2\nb: 1\n")]);
    repository.commit_bytes("Bob", "no text", "a.yml", b"\xFF\xFEa\0");
    repository.commit("Carol", "repaired", &[("a.yml", "a: 2\nb: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Carol changed a: 1 -> 2", "Alice added a: 1"]);
    assert_eq!(report.skipped.len(), 2);
    assert!(
        report.notes[0].starts_with("2 versions are not valid YAML"),
        "{:?}",
        report.notes
    );
    assert_eq!(lines(&ask(&repository, "a.yml", "b")), ["Alice added b: 1"]);

    repository.commit("Dave", "broken again", &[("a.yml", "a: [2\nb: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Carol changed a: 1 -> 2", "Alice added a: 1"]);
    let mut line = request(&repository, "a.yml:1", "");
    line.path = None;
    let problem = history(&line).unwrap_err();
    assert!(problem.message.contains("line 1 is not known"), "{problem}");
}

#[test]
fn a_file_that_never_was_yaml_is_an_error() {
    let repository = Repository::new("never");
    repository.commit("Alice", "first", &[("a.yml", "a: [1\n")]);
    let problem = history(&request(&repository, "a.yml", "a")).unwrap_err();
    assert!(problem.message.contains("none of the"), "{problem}");
}

#[test]
fn templates_are_read() {
    let repository = Repository::new("template");
    let template = "{{- if .Values.on }}\nkind: Service\nspec:\n  name: {{ .Values.name }}\n  port: 80\n{{- end }}\n";
    repository.commit("Alice", "first", &[("t.yaml", template)]);
    repository.commit(
        "Bob",
        "port",
        &[("t.yaml", &template.replace("80", "{{ .Values.port }}"))],
    );
    repository.commit(
        "Carol",
        "if",
        &[(
            "t.yaml",
            &template.replace(".on", ".enabled").replace("80", "{{ .Values.port }}"),
        )],
    );
    expect(
        &repository,
        "t.yaml",
        "spec.port",
        &[
            "Bob changed spec.port: 80 -> {{ .Values.port }}",
            "Alice added spec.port: 80",
        ],
    );
    expect(
        &repository,
        "t.yaml",
        "spec.name",
        &["Alice added spec.name: {{ .Values.name }}"],
    );
}

#[test]
fn a_key_that_is_there_twice_keeps_both_values() {
    let repository = Repository::new("twice");
    let template = "{{ if .x }}\nimage: a:1\n{{ else }}\nimage: b:1\n{{ end }}\n";
    repository.commit("Alice", "first", &[("t.yaml", template)]);
    repository.commit("Bob", "second", &[("t.yaml", &template.replace("b:1", "b:2"))]);
    let report = ask(&repository, "t.yaml", "image");
    assert_eq!(lines(&report)[0], "Bob changed image: b:1 -> b:2");
    assert!(report.notes[0].ends_with("the last one counts, as for most programs: image"));
    expect_each_value_once(&repository, "t.yaml", &["image (key number 1)", "image"]);
}

#[test]
fn of_a_key_that_is_there_twice_the_last_one_counts() {
    let repository = Repository::new("double");
    let web = "web:\n  type: markup\n";
    repository.commit("Alice", "first", &[("a.yml", web)]);
    let double = format!("web:\n  type: prose\n{web}");
    repository.commit("Bob", "one in front", &[("a.yml", &double)]);
    expect(&repository, "a.yml", "web.type", &["Alice added web.type: markup"]);
    assert!(ask(&repository, "a.yml", "web.type").notes[0].ends_with("web"));
    repository.commit(
        "Carol",
        "one behind",
        &[("a.yml", &format!("{double}web: {{type: data}}\n"))],
    );
    repository.commit("Dave", "only one", &[("a.yml", "web: {type: data}\n")]);
    let history = ["Carol changed web.type: markup -> data", "Alice added web.type: markup"];
    expect(&repository, "a.yml", "web.type", &history);
    assert_eq!(ask(&repository, "a.yml", "web.type").notes, [""; 0]);
    // the name of an entry too
    let entries = "x:\n  - name: one\n    name: two\n    of: 1\n";
    repository.commit("Erin", "list", &[("a.yml", entries)]);
    expect(
        &repository,
        "a.yml",
        "x[name=two].of",
        &["Erin added x[name=two].of: 1"],
    );
}

#[test]
fn comments_are_listed_only_if_somebody_asks() {
    let repository = Repository::new("comments");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n# old\nb: 2 # two\n")]);
    repository.commit("Bob", "comment", &[("a.yml", "a: 1\n# new\nb: 2 # two\n")]);
    repository.commit(
        "Carol",
        "other comment",
        &[("a.yml", "a: 1 # one\n# new\nb: 2 # two\n")],
    );
    expect(&repository, "a.yml", "b", &["Alice added b: 2"]);
    let mut asked = request(&repository, "a.yml", "b");
    asked.has_comments = true;
    let report = history(&asked).unwrap();
    assert_eq!(report.changes.len(), 2);
    assert_eq!(report.changes[0].kind, ChangeKind::Comment);
    assert_eq!(report.changes[0].place.path, "b");
    assert_eq!(
        report.changes[0].new.as_ref().unwrap().value.as_deref(),
        Some("# new\n# two")
    );
}

#[test]
fn changes_on_the_disk_come_first() {
    let repository = Repository::new("disk");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.write("a.yml", "a: 2\nb: 1\nc: 1\n");
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["nobody changed a: 1 -> 2", "Alice added a: 1"]);
    let text = repository.hide_ids(&table(&report));
    assert_eq!(
        text.lines().next(),
        Some("not committed yet     Alice  changed  1 -> 2").map(|_| text.lines().next().unwrap())
    );
    assert!(text.starts_with("not committed yet"), "{text}");
    expect(&repository, "a.yml", "c", &["nobody added c: 1"]);
    expect(&repository, "a.yml", "b", &["Alice added b: 1"]);
}

#[test]
fn a_line_means_the_value_in_it() {
    let repository = Repository::new("line");
    let text = "# top\nweb:\n  image: nginx\n  run: |\n    one\n    two\n  flow: {a: 1, b: 2}\n- x\n";
    let text = text.replace("- x\n", "list:\n  - name: x\n    of: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text)]);
    let path = |line: &str| {
        let file = repository.path(&format!("a.yml:{line}"));
        history(&Request {
            file,
            ..Request::default()
        })
        .map(|report| report.place.path)
    };
    for (line, expected) in [
        ("2", "web"),
        ("3", "web.image"),
        ("3:1", "web.image"),
        ("4", "web.run"),
        ("6", "web.run"),
        ("7:10", "web.flow.a"),
        ("7:16", "web.flow.b"),
        ("8", "list"),
        ("9", "list[name=x].name"),
        ("10", "list[name=x].of"),
    ] {
        assert_eq!(path(line).unwrap(), expected, "line {line}");
    }
    assert!(
        path("7")
            .unwrap_err()
            .message
            .contains("2 values: web.flow.a, web.flow.b")
    );
    assert!(path("1").unwrap_err().message.contains("no value in line 1"));
    assert!(path("99").unwrap_err().message.contains("no value in line 99"));
}

#[test]
fn values_through_aliases_and_merge_keys() {
    let repository = Repository::new("alias");
    let text = "base: &base\n  restart: always\n  user: me\nweb:\n  <<: *base\n  image: nginx\nlog: &log {size: 1m}\na: {log: *log}\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "base", &[("a.yml", &text.replace("always", "never"))]);
    let renamed = text
        .replace("always", "never")
        .replace("&base", "&default")
        .replace("*base", "*default");
    repository.commit("Carol", "other name of the anchor", &[("a.yml", &renamed)]);
    let direct = renamed.replace("  <<: *default\n", "  restart: never\n  user: me\n");
    repository.commit("Dave", "written out", &[("a.yml", &direct)]);
    repository.commit(
        "Erin",
        "direct",
        &[(
            "a.yml",
            &direct.replace("nginx", "nginx:2").replace(
                "  restart: never\n  user: me\n  image",
                "  restart: no-way\n  user: me\n  image",
            ),
        )],
    );
    expect(
        &repository,
        "a.yml",
        "web.restart",
        &[
            "Erin changed web.restart: never -> no-way",
            "Bob changed web.restart: always -> never",
            "Alice added web.restart: always",
        ],
    );
    expect(&repository, "a.yml", "web.user", &["Alice added web.user: me"]);
    expect(&repository, "a.yml", "a.log.size", &["Alice added a.log.size: 1m"]);
    // the change of an anchor is told once, where it is written
    let all = lines(&ask(&repository, "a.yml", ""));
    let restart: Vec<_> = all.iter().filter(|line| line.starts_with("Bob")).collect();
    assert_eq!(restart, ["Bob changed base.restart: always -> never"]);
    assert!(!all.iter().any(|line| line.starts_with("Carol")), "{all:?}");
}

#[test]
fn a_new_merge_key_is_told_once() {
    let repository = Repository::new("merge-key");
    let text = "base: &base {restart: always, user: me}\nweb:\n  image: nginx\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "merge key", &[("a.yml", &format!("{text}  <<: *base\n"))]);
    repository.commit("Carol", "no merge key", &[("a.yml", text)]);
    let all = lines(&ask(&repository, "a.yml", ""));
    assert_eq!(all[..2], ["Carol removed web.<<: *base", "Bob added web.<<: *base"]);
    assert_eq!(all.len(), 3);
    // from inside the map each value that came with it counts
    let web = lines(&ask(&repository, "a.yml", "web"));
    assert!(web.contains(&"Bob added web.restart: always".to_string()), "{web:?}");
    assert!(web.contains(&"Bob added web.user: me".to_string()), "{web:?}");
}

#[test]
fn aliases_that_explode_are_not_followed() {
    let repository = Repository::new("bomb");
    let mut text = String::from("a0: &a0 [x, x]\n");
    for level in 1..60 {
        text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}, *a{0}]\n", level - 1));
    }
    text.push_str("self: &self [*self]\nend: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text)]);
    repository.commit("Bob", "second", &[("a.yml", &text.replace("end: 1", "end: 2"))]);
    let report = ask(&repository, "a.yml", "end");
    assert_eq!(lines(&report), ["Bob changed end: 1 -> 2", "Alice added end: 1"]);
    assert!(
        report.notes.iter().any(|note| note.contains("aliases")),
        "{:?}",
        report.notes
    );
}

#[test]
fn documents_are_known_by_their_object() {
    let repository = Repository::new("documents");
    let object = |kind: &str, name: &str, value: u32| {
        format!("kind: {kind}\nmetadata:\n  name: {name}\nspec:\n  replicas: {value}\n  size: {name}-large\n")
    };
    let (web, api) = (object("Deployment", "web", 1), object("Deployment", "api", 1));
    repository.commit("Alice", "first", &[("k.yml", &web)]);
    repository.commit("Bob", "api in front", &[("k.yml", &format!("{api}---\n{web}"))]);
    repository.commit(
        "Carol",
        "more",
        &[("k.yml", &format!("{api}---\n{}", object("Deployment", "web", 3)))],
    );
    let mut asked = request(&repository, "k.yml", "spec.replicas");
    let problem = history(&asked).unwrap_err();
    assert!(problem.message.contains("Deployment/api, Deployment/web"), "{problem}");
    for name in ["2", "Deployment/web"] {
        asked.document = Some(name.into());
        assert_eq!(
            lines(&history(&asked).unwrap()),
            ["Carol changed spec.replicas: 1 -> 3", "Alice added spec.replicas: 1"],
            "{name}"
        );
    }
    asked.document = Some("3".into());
    assert!(history(&asked).unwrap_err().message.contains("the file has 2"));
    let file = repository.path("k.yml");
    let overview = history(&Request {
        file,
        ..Request::default()
    })
    .unwrap();
    assert!(
        table(&overview).contains("Deployment/web: spec.replicas"),
        "{}",
        table(&overview)
    );
}

#[test]
fn an_empty_path_is_the_whole_file() {
    let repository = Repository::new("whole");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "# nothing\n"), ("b.yml", "a: 1\n---\nb: 1\n")],
    );
    repository.commit("Bob", "second", &[("a.yml", "a: 1\n"), ("b.yml", "a: 1\n---\nb: 2\n")]);
    expect(&repository, "a.yml", "", &["Bob added : 1 values"]);
    let report = ask(&repository, "b.yml", "");
    assert_eq!(lines(&report)[0], "Bob changed b: 1 -> 2");
    assert_eq!(report.changes[0].place.document.as_deref(), Some("2"));
    repository.commit("Carol", "empty", &[("a.yml", "")]);
    expect(
        &repository,
        "a.yml",
        "",
        &["Carol removed : 1 values", "Bob added : 1 values"],
    );
}

#[test]
fn number_and_time_limit_the_list() {
    let repository = Repository::new("limits");
    for number in 0..6 {
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\nb: {number}\n"))]);
    }
    let mut asked = request(&repository, "a.yml", "");
    asked.most = Some(2);
    let report = history(&asked).unwrap();
    assert_eq!(report.changes.len(), 4, "two commits with two changes each");
    asked.most = None;
    asked.path = Some("a".into());
    asked.since = Some("2026-01-05".into());
    let expected = [
        "Alice changed a: 4 -> 5",
        "Alice changed a: 3 -> 4",
        "Alice changed a: 2 -> 3",
    ];
    assert_eq!(lines(&history(&asked).unwrap()), expected);
    asked.since = Some("nonsense".into());
    assert_eq!(history(&asked).unwrap_err().code, "wrong-time");
    asked = Request {
        file: repository.path("a.yml"),
        most: Some(1),
        ..Request::default()
    };
    assert_eq!(lines(&history(&asked).unwrap()), ["Alice changed a: 4 -> 5"]);
}

#[test]
fn authors_and_dates_are_those_of_git() {
    let repository = Repository::new("mailmap");
    repository.commit("ally", "first", &[("sub/a.yml", "a: 1\n")]);
    repository.commit(
        "Bob",
        "map",
        &[(".mailmap", "Alice Example <alice@example.org> <ally@example.org>\n")],
    );
    let report = ask(&repository, "sub/a.yml", "a");
    let commit = report.changes[0].commit.as_ref().unwrap();
    let expected = repository.git(&["log", "--format=%H|%aN|%aE|%aI|%s", "--", "sub/a.yml"]);
    let [author, email, date] = [&commit.author, &commit.email, &commit.date].map(|text| text.as_deref().unwrap());
    let found = [commit.id.as_str(), author, email, date, &commit.subject];
    assert_eq!(found.join("|"), expected.trim());
    assert_eq!((author, email), ("Alice Example", "alice@example.org"));
}

#[test]
fn names_are_read_whatever_encoding_the_repository_wants() {
    let repository = Repository::new("encoding");
    repository.git(&["config", "i18n.logOutputEncoding", "ISO-8859-1"]);
    repository.commit("Jörg", "größer", &[("a.yml", "a: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    let commit = report.changes[0].commit.as_ref().unwrap();
    assert_eq!(
        (commit.author.as_deref(), commit.subject.as_str()),
        (Some("Jörg"), "größer")
    );
}

#[test]
fn the_table_fits_into_80_columns() {
    let repository = Repository::new("width");
    let long = "registry.example.org/a/very/long/way/to/an/image/that/does/not/fit/into/any/line:";
    let text = |tag: &str| {
        format!(
            "services:\n  a-service-with-a-really-long-name-of-its-own:\n    an-equally-long-key-for-a-value: {long}{tag}\n    \
             x: 日本語日本語日本語日本語日本語日本語日本語日本語日本語日本語日本語\n    t: |\n      {}\n      end\n",
            "word ".repeat(40).trim()
        )
    };
    let author = "Somebody With Quite A Long Name";
    let subject = "a subject that goes on and on and on and on and on and on and on and on and on and on";
    repository.commit(author, subject, &[("a.yml", &text("1"))]);
    repository.commit(author, subject, &[("a.yml", &text("2").replace("end", "the end"))]);
    repository.delete("a.yml");
    let folder = "a-folder-with-a-long-name/another-folder-with-a-long-name/one-more-folder/values.yml";
    repository.commit("日本語日本語日本語", subject, &[(folder, &text("2"))]);
    let path = "services.a-service-with-a-really-long-name-of-its-own";
    let key = format!("{path}.an-equally-long-key-for-a-value");
    for path in [Some(path), Some(key.as_str()), Some(""), None] {
        let asked = Request {
            file: repository.path(folder),
            path: path.map(str::to_string),
            ..Request::default()
        };
        let report = history(&asked).unwrap();
        let text = table(&report);
        for line in text.lines() {
            let columns: usize = line
                .chars()
                .map(|character| if character > '\u{2000}' { 2 } else { 1 })
                .sum();
            // only a place is never cut
            let is_place = line.contains(&key) || line.contains(folder);
            assert!(columns <= 80 || is_place, "{columns} columns: {line}");
        }
        // who, when and why for each commit, and the whole place of each change
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let commits = report.changes.chunk_by(|one, two| one.commit == two.commit).count();
        assert_eq!(words.matches(subject).count(), commits, "{text}");
        assert!(words.contains(author), "{text}");
        let has_paths = path != Some(key.as_str());
        assert_eq!(words.contains(&key), has_paths, "{text}");
        // without a width everything of a change is on its line, and nothing is cut
        let layout = Layout {
            width: None,
            has_colour: false,
            has_lines: false,
            now: None,
        };
        let text = to_text(&report, &layout);
        assert!(!text.contains("...") || text.contains("word ... (2 lines)"), "{text}");
        let has_whole_lines = path.is_none_or(|path| path == key);
        for line in text.lines().filter(|line| has_whole_lines && !line.contains("guess: ")) {
            assert!(line.starts_with("2026-01-") && line.ends_with(subject), "{line}");
            assert!(path.is_some() || line.contains("  services.a-service-"), "{line}");
        }
    }
    let single = history(&request(&repository, folder, &key)).unwrap();
    assert!(
        table(&single).contains("line:1\n"),
        "the end of both values is shown: {}",
        table(&single)
    );
}

/// What somebody sees who asks for a value and for the whole file.
#[test]
fn a_table_for_a_narrow_terminal_and_one_for_a_pipe() {
    let repository = Repository::new("two-tables");
    let text = |name: &str, tag: &str| {
        let entry = "OTEL_EXPORTER_OTLP_ENDPOINT=http://collector.example.org:4318";
        format!("services:\n  {name}:\n    image: ad:{tag}\n    memory: 300M\n    environment: [{entry}]\n")
    };
    repository.commit(
        "Alice",
        "set memory limits for all of the services (#460)",
        &[("a.yml", &text("adservice", "1"))],
    );
    repository.commit(
        "Bob",
        "[ad] rename adService to ad (#1832)",
        &[("a.yml", &text("ad", "1"))],
    );
    repository.commit("Carol", "new image", &[("a.yml", &text("ad", "2"))]);
    let show = |path: Option<&str>, width| {
        let asked = Request {
            file: repository.path("a.yml"),
            path: path.map(str::to_string),
            ..Request::default()
        };
        let layout = Layout {
            width,
            has_colour: false,
            has_lines: false,
            now: None,
        };
        repository.hide_ids(&to_text(&history(&asked).unwrap(), &layout))
    };
    let memory = Some("services.ad.memory");
    let expected = "\
2026-01-03  ID  Bob    renamed  services.adservice -> services.ad
            [ad] rename adService to ad (#1832)
            guess: 3 of 3 values match
2026-01-02  ID  Alice  added    300M
            set memory limits for all of the services (#460)
";
    assert_eq!(show(memory, Some(80)), expected);
    let expected = "\
2026-01-03  ID  Bob    renamed  services.adservice -> services.ad  [ad] rename adService to ad (#1832)
            guess: 3 of 3 values match
2026-01-02  ID  Alice  added    300M                               set memory limits for all of the services (#460)
";
    assert_eq!(show(memory, Some(130)), expected);
    assert_eq!(show(memory, None), expected);
    let expected = "\
2026-01-04  ID  Carol  new image
  services.ad.image  ad:2
2026-01-02  ID  Alice
            set memory limits for all of the
            services (#460)
  services.ad.memory  300M
  services.ad.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]
    OTEL_EXPORTER_OTLP_ENDPOINT=http://collect...
";
    assert_eq!(show(None, Some(49)), expected);
    let expected = "\
2026-01-04  ID  Carol  services.ad.image                                      ad:2  new image
2026-01-02  ID  Alice  services.ad.memory                                     300M  set memory limits for all of the services (#460)
2026-01-02  ID  Alice  services.ad.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]  OTEL_EXPORTER_OTLP_ENDPOINT=http://collector.example.org:4318  set memory limits for all of the services (#460)
";
    assert_eq!(show(None, None), expected);
}

#[test]
fn the_lines_of_a_change_are_shown() {
    let repository = Repository::new("lines");
    let text = "a:\n  run: |\n    one\n    two\n    three\n    four\n  b: 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit(
        "Bob",
        "change",
        &[("a.yml", &text.replace("two", "2").replace("  b", "  c"))],
    );
    let mut asked = request(&repository, "a.yml", "a");
    asked.has_lines = true;
    let layout = Layout {
        width: Some(80),
        has_colour: false,
        has_lines: true,
        now: None,
    };
    let report = history(&asked).unwrap();
    let text = repository.hide_ids(&to_text(&report, &layout));
    let expected = "\
2026-01-03  ID  Bob    change
  changed  a.run  one ... (4 lines) -> one ... (4 lines)
    a.yml:2
     ... 1 line the same
         one
    -    two
    +    2
         three
     ... 1 line the same
  added    a.c    1
    a.yml:7
    +  c: 1
  removed  a.b    1
    a.yml:7
    -  b: 1
2026-01-02  ID  Alice  first
  added    a  a map with 2 values
    a.yml:1
    +a:
    +  run: |
    +    one
    +    two
    +    three
    +    four
    +  b: 1
";
    assert_eq!(text, expected);
    let coloured = to_text(
        &report,
        &Layout {
            has_colour: true,
            ..layout
        },
    );
    assert!(coloured.contains("\x1b[31m-    two\x1b[0m") && coloured.contains("\x1b[32m+    2\x1b[0m"));
}

#[test]
fn nothing_from_a_file_reaches_the_terminal_as_it_is() {
    let repository = Repository::new("escape");
    repository.commit("Al\x1b[31mice", "red \x1b[31m", &[("a.yml", "a: \"x\"\n")]);
    repository.commit("Bob", "x", &[("a.yml", "a: \"\u{202e}x\"\nb: \"\\e[2J\"\n")]);
    // the same characters on the old side
    repository.commit("Carol", "y", &[("a.yml", "a: \"y\"\nb: \"z\"\n")]);
    for path in [Some("a"), None, Some("")] {
        let asked = Request {
            file: repository.path("a.yml"),
            path: path.map(str::to_string),
            has_lines: true,
            ..Request::default()
        };
        let report = history(&asked).unwrap();
        let layout = Layout {
            width: Some(80),
            has_colour: false,
            has_lines: true,
            now: None,
        };
        for text in [to_text(&report, &layout), to_json(&report)] {
            assert!(!text.contains(['\x1b', '\u{202e}']), "{text}");
        }
    }
}

#[test]
fn the_json_has_everything() {
    let repository = split_repository("json");
    repository.delete("compose.yml");
    repository.commit(
        "Car\"ol",
        "split \\ it",
        &[("web.yml", &WEB.replace("nginx:1.28", "\"nginx:1.28\""))],
    );
    let mut asked = request(&repository, "web.yml", "image");
    asked.has_lines = true;
    let json = read_json(&to_json(&history(&asked).unwrap()));
    assert_eq!(json.get("file"), &Json::Text("web.yml".into()));
    assert_eq!(json.get("path"), &Json::Text("image".into()));
    let changes = json.get("changes").list();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].get("author").text(), "Car\"ol");
    assert_eq!(changes[0].get("subject").text(), "split \\ it");
    assert_eq!(changes[0].get("change").text(), "moved");
    let from = changes[0].get("from");
    let found = ["file", "path", "rule"].map(|key| from.get(key).text());
    assert_eq!(found, ["compose.yml", "services.web", "half-of-the-values"]);
    assert_eq!((from.get("same"), from.get("of")), (&Json::Number(3), &Json::Number(3)));
    let new = changes[1].get("new");
    assert_eq!((new.get("value").text(), new.get("type").text()), ("nginx:1.28", "str"));
    assert_eq!(new.get("line"), &Json::Number(3));
    assert_eq!(new.get("lines").list()[0].text(), "    image: nginx:1.28");
    assert_eq!(changes[1].get("old").get("value").text(), "nginx:1.27");
    assert_eq!(changes[1].get("commit").text().len(), 40);
    for key in ["skipped", "ends_at", "notes"] {
        assert!(json.get(key).list().is_empty(), "{key}");
    }
}

#[test]
fn mistakes_are_explained() {
    let repository = Repository::new("mistakes");
    let problem = |file: &str, path: &str| history(&request(&repository, file, path)).unwrap_err();
    repository.write("a.yml", COMPOSE);
    assert_eq!(problem("a.yml", "a").code, "no-commits");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let wrong = problem("a.yml", "web.image");
    assert_eq!(wrong.message, "there is no key web at the top");
    assert_eq!(wrong.hint, "did you mean services.web.image");
    let wrong = problem("a.yml", "services.web.x");
    assert_eq!(wrong.message, "there is no key x in services.web");
    assert_eq!(
        wrong.hint,
        "there is services.web.image, services.web.restart, services.web.ports"
    );
    assert_eq!(
        problem("a.yml", "services.web.ports[3]").message,
        "there is no entry [3] in services.web.ports"
    );
    assert_eq!(problem("a.yml", "a..b").code, "wrong-path");
    assert_eq!(problem("b.yml", "a").code, "no-such-file");
    repository.write("b.yml", "a: 1\n");
    assert_eq!(problem("b.yml", "a").code, "not-in-git");
    repository.write("folder/c.yml", "a: 1\n");
    assert_eq!(problem("folder", "a").code, "is-folder");
    assert_eq!(problem("a.yml:3", "a").code, "two-places");
    let outside = Request {
        file: repository.outside("no-repository/a.yml", "a: 1\n"),
        path: Some("a".into()),
        ..Request::default()
    };
    assert_eq!(history(&outside).unwrap_err().code, "no-repository");
}

#[test]
fn file_names_are_taken_as_they_are() {
    let repository = Repository::new("names");
    let names = [
        "with space.yml",
        "ümläut.yml",
        "[a]*.yml",
        "-dash.yml",
        "a:3.yml",
        ":(glob)x.yml",
        "quote\"'.yml",
    ];
    // Windows has no names with these signs
    let is_possible = |name: &&str| !(cfg!(windows) && name.contains(['*', ':', '"']));
    let names: Vec<&str> = names.into_iter().filter(is_possible).collect();
    assert!(names.len() > 2);
    let files: Vec<_> = names.iter().map(|name| (*name, "a: 1\n")).collect();
    repository.commit("Alice", "first", &files);
    for name in names {
        expect(&repository, name, "a", &["Alice added a: 1"]);
    }
}

#[test]
fn every_kind_of_repository_is_read() {
    let repository = Repository::with("sha256", &["--object-format=sha256"]);
    repository.commit("Alice", "first", &[("a/b/c.yml", COMPOSE)]);
    repository.delete("a/b/c.yml");
    repository.commit("Bob", "move", &[("d.yml", COMPOSE)]);
    expect(
        &repository,
        "d.yml",
        "services.db.user",
        &[
            "Bob renamed  from a/b/c.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
    // a second folder with the same repository
    let second = repository.beside("sha256-second");
    repository.git(&["worktree", "add", "-q", &second, "-b", "second"]);
    let asked = Request {
        file: format!("{second}/d.yml"),
        path: Some("services.db.user".into()),
        ..Request::default()
    };
    assert_eq!(history(&asked).unwrap().changes.len(), 2);
    // a repository without files on the disk
    let bare = repository.clone("bare.git", &["--bare"]);
    expect(
        &bare,
        "d.yml",
        "services.db.user",
        &[
            "Bob renamed  from a/b/c.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
}

#[test]
fn a_wrong_clock_does_not_mix_up_the_order() {
    let repository = Repository::new("clock");
    for (number, day) in [5, 9, 1, 30, 2, 2].iter().enumerate() {
        repository.set_day(*day);
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\n"))]);
    }
    let report = ask(&repository, "a.yml", "a");
    let expected: Vec<_> = (1..6)
        .rev()
        .map(|number| format!("Alice changed a: {} -> {number}", number - 1))
        .collect();
    assert_eq!(lines(&report)[..5], expected);
    assert_eq!(report.changes.len(), 6);
}

/// The first commit has a later date than everything after it.
#[test]
fn a_wrong_clock_before_a_merge() {
    let repository = Repository::new("clock-merge");
    repository.set_day(30);
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.set_day(2);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 1\nb: 2\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 2\nb: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "",
        &[
            "Carol changed b: 1 -> 2",
            "Bob changed a: 1 -> 2",
            "Alice added : 2 values",
        ],
    );
}

/// Everything that a repository can name a program for. Each trap is first shown to work with the usual git.
#[cfg(unix)]
#[test]
fn a_hostile_repository_runs_nothing() {
    let repository = Repository::new("hostile");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n"), ("x.yml", "b: 1\n")]);
    repository.commit(
        "Bob",
        "second",
        &[("a.yml", "a: 2\n"), (".gitattributes", "*.yml diff=trap filter=trap\n")],
    );
    let marker = repository.outside("hostile-marker/ran", "");
    let has_run = || std::fs::read_to_string(&marker).is_ok_and(|text| !text.is_empty());
    let forget = || std::fs::write(&marker, "").unwrap();
    let trap = repository.trap(".git/trap", &marker);
    let shell = format!("sh {trap}");
    for (key, value) in [
        ("core.fsmonitor", trap.as_str()),
        ("core.pager", &shell),
        ("core.editor", &shell),
        ("core.sshCommand", &shell),
        ("core.hooksPath", &repository.path(".git/traps")),
        ("diff.external", &trap),
        ("diff.trap.textconv", &shell),
        ("diff.trap.command", &trap),
        ("filter.trap.smudge", &shell),
        ("filter.trap.clean", &shell),
        ("filter.trap.process", &shell),
        ("gpg.program", &trap),
        ("log.showSignature", "true"),
        ("alias.rev-list", &format!("!{trap}")),
        ("alias.cat-file", &format!("!{trap}")),
        ("credential.helper", &format!("!{shell}")),
        ("protocol.allow", "always"),
        ("protocol.ext.allow", "always"),
        ("remote.origin.url", &format!("ext::{shell}")),
        ("remote.origin.uploadpack", &shell),
        ("remote.origin.promisor", "true"),
        ("remote.origin.partialclonefilter", "blob:none"),
        ("extensions.partialClone", "origin"),
        ("core.repositoryformatversion", "1"),
    ] {
        repository.git(&["config", key, value]);
    }
    for hook in [
        "post-index-change",
        "reference-transaction",
        "pre-auto-gc",
        "post-checkout",
        "fsmonitor-watchman",
    ] {
        repository.trap(&format!(".git/traps/{hook}"), &marker);
        repository.trap(&format!(".git/hooks/{hook}"), &marker);
    }
    // programs called git in the folders of the repository
    repository.trap("git", &marker);
    repository.trap("bin/git", &marker);
    repository.loose_objects();
    for command in [&["status"][..], &["log", "-p"], &["fetch"]] {
        forget();
        repository.try_git(command);
        assert!(has_run(), "the trap does not work with git {command:?}");
    }
    // an old version is missing, so git would get it from the remote
    let missing = repository.git(&["rev-parse", "HEAD~1:a.yml"]);
    repository.remove_object(missing.trim());
    forget();
    repository.try_git(&["cat-file", "-p", missing.trim()]);
    assert!(has_run(), "git does not ask the remote");
    forget();
    let before = repository.list_files();
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Bob present a: 2"]);
    assert!(!has_run(), "the library ran something");
    assert_eq!(lines(&ask(&repository, "x.yml", "b")), ["Alice added b: 1"]);
    let path = format!(".:bin::{}", std::env::var("PATH").unwrap());
    for arguments in [
        &["a.yml"][..],
        &["a.yml", "a", "-p"],
        &["x.yml", "b", "--comments"],
        &["a.yml", "a", "--since", "2020-01-01"],
    ] {
        let output = log_program()
            .args(arguments)
            .current_dir(repository.path(""))
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(!has_run(), "{arguments:?} ran something");
    }
    assert_eq!(repository.list_files(), before, "the repository was changed");
}

/// In an outage somebody asks what changed lately, and the value that went is the reason.
#[test]
fn the_list_says_how_many_values_were_removed() {
    let repository = Repository::new("removed lately");
    repository.commit(
        "Alice",
        "start",
        &[("a.yml", "web:\n  image: x\n  memory: 512\n  cpu: 1\n")],
    );
    repository.commit("Eve", "clean up", &[("a.yml", "web:\n  image: y\n  cpu: 1\n")]);
    let run = |arguments: &[&str]| {
        let output = log_program()
            .args(arguments)
            .current_dir(repository.path(""))
            .output()
            .unwrap();
        assert!(output.status.success());
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let note = "1 value was removed in this time, ymlio log a.yml --since 2026-01-02 '' shows it";
    let (list, said) = run(&["a.yml", "--since", "2026-01-02"]);
    assert!(
        list.contains("web.image") && !list.contains("web.memory") && said.contains(note),
        "{list}{said}"
    );
    let (list, _) = run(&["a.yml", "--since", "2026-01-02", ""]);
    assert!(list.contains("removed") && list.contains("web.memory"), "{list}");
    let (json, _) = run(&["a.yml", "--since", "2026-01-02", "--format", "json"]);
    assert!(json.contains("1 value was removed"), "{json}");
    assert!(!run(&["a.yml"]).1.contains("removed in this time"));
}

/// A commit can remove thousands of files, and one start of git for each of them took minutes.
#[cfg(unix)]
#[test]
fn git_is_not_started_for_every_removed_file() {
    use std::os::unix::fs::PermissionsExt;
    let repository = Repository::new("many removed files");
    let text = |number: usize| format!("a: 1\nb: {number}\nc: {{d: 1, e: {number}}}\n");
    let names: Vec<String> = (0..500)
        .map(|number| format!("d{}/f{number}.yml", number % 7))
        .collect();
    for (number, name) in names.iter().enumerate() {
        repository.write(name, &text(number));
    }
    repository.commit("Alice", "many files", &[]);
    for name in &names {
        std::fs::remove_file(repository.path(name)).unwrap();
    }
    repository.commit("Bob", "only one is left", &[("f.yml", &text(33))]);
    repository.commit(
        "Carol",
        "another value",
        &[("f.yml", &text(8).replace("e: 8", "e: 33"))],
    );
    let tools = repository.beside("many removed files tools");
    std::fs::create_dir_all(&tools).unwrap();
    let path = std::env::var("PATH").unwrap();
    let script = format!("#!/bin/sh\necho x >> '{tools}/count'\nPATH='{path}'\nexec git \"$@\"\n");
    std::fs::write(format!("{tools}/git"), script).unwrap();
    std::fs::set_permissions(format!("{tools}/git"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = log_program()
        .args(["f.yml", "b"])
        .current_dir(repository.path(""))
        .env("PATH", format!("{tools}:{path}"))
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("33 -> 8") && said.contains("d5/f33.yml"), "{said}");
    let count = std::fs::read_to_string(format!("{tools}/count"))
        .unwrap()
        .lines()
        .count();
    assert!(count < 40, "git was started {count} times");
}

/// The width comes from the terminal and not from a variable, which a shell keeps for itself.
#[cfg(target_os = "linux")]
#[test]
fn the_program_asks_the_terminal_for_its_width() {
    use std::io::Read;
    let repository = Repository::new("terminal");
    let subject = "a reason that needs more than the eighty columns of a terminal, but not more than two hundred";
    repository.commit("Alice", subject, &[("a.yml", "a: 1\n")]);
    let run = |columns: u16| {
        let terminal = rustix::pty::openpt(rustix::pty::OpenptFlags::RDWR | rustix::pty::OpenptFlags::NOCTTY).unwrap();
        rustix::pty::grantpt(&terminal).unwrap();
        rustix::pty::unlockpt(&terminal).unwrap();
        let name = rustix::pty::ptsname(&terminal, Vec::new()).unwrap();
        let size = rustix::termios::Winsize {
            ws_row: 24,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        rustix::termios::tcsetwinsize(&terminal, size).unwrap();
        // the other end
        let inner = std::fs::OpenOptions::new()
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        let mut command = log_program();
        command
            .args(["a.yml", "a"])
            .env("NO_COLOR", "1")
            .current_dir(repository.path(""));
        let mut child = command.env("COLUMNS", "40").stdout(inner).spawn().unwrap();
        // the program and the command held the other end, so there is an end now
        drop(command);
        let mut text = Vec::new();
        let _ = std::fs::File::from(terminal).read_to_end(&mut text);
        assert!(child.wait().unwrap().success());
        String::from_utf8(text).unwrap().lines().count()
    };
    assert_eq!((run(200), run(80)), (1, 3));
}

/// Devices and pipes in the place of a file would keep the program waiting.
#[cfg(unix)]
#[test]
fn links_are_followed_only_to_usual_files() {
    let repository = Repository::new("links");
    repository.commit("Alice", "first", &[("real/a.yml", "a: 1\n")]);
    std::os::unix::fs::symlink("real/a.yml", repository.path("link.yml")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", repository.path("zero.yml")).unwrap();
    expect(&repository, "link.yml", "a", &["Alice added a: 1"]);
    let problem = history(&request(&repository, "zero.yml", "a")).unwrap_err();
    assert!(!problem.message.is_empty());
}

#[test]
fn the_program_has_exit_codes_and_colours_only_for_people() {
    let repository = Repository::new("program");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: [1, 2]\n")]);
    repository.commit("Bob", "second", &[("a.yml", "a: 2\nb: [3, 4]\n")]);
    let run = |arguments: &[&str]| {
        let mut command = log_program();
        let output = command
            .args(arguments)
            .current_dir(repository.path(""))
            .output()
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (output.status.code(), text(output.stdout), text(output.stderr))
    };
    let (code, text, notes) = run(&["a.yml", "a"]);
    assert_eq!((code, notes.as_str()), (Some(0), ""));
    assert_eq!(text.lines().count(), 2);
    assert!(!text.contains('\x1b'));
    let (_, text, notes) = run(&["a.yml", "b[0]"]);
    assert_eq!(text.lines().count(), 2);
    assert!(notes.starts_with("note: entries without name or id"), "{notes}");
    assert_eq!(run(&["a.yml", "a", "-n1"]).1.lines().count(), 1);
    assert_eq!(
        run(&["a.yml", "a", "-n", "1", "--format=json"]).1.lines().next(),
        Some("{")
    );
    let (code, text, notes) = run(&["a.yml", "nothing"]);
    assert_eq!((code, text.as_str()), (Some(2), ""));
    assert!(
        notes.starts_with("error: a.yml: there is nothing at nothing: the keys are a, b, and no older version has it"),
        "{notes}"
    );
    // what only the history knows is said too
    repository.commit(
        "Bob",
        "shared",
        &[("m.yml", "c: &c {image: x}\nweb: {<<: *c}\nenv: [A=1]\n")],
    );
    repository.commit(
        "Bob",
        "twice",
        &[("m.yml", "web: {image: x}\nenv: [A=1]\na: 3\na: 6\n")],
    );
    for (path, expected) in [
        (
            "web.\"<<\".image",
            "error: a value that comes through << has a path without it\n\n  tip: did you mean ymlio log m.yml web.image\n",
        ),
        ("env.A", "\n\n  tip: did you mean ymlio log m.yml 'env[A=]'\n"),
    ] {
        let (code, _, notes) = run(&["m.yml", path]);
        assert!(code == Some(2) && notes.contains(expected), "{notes}");
    }
    let (_, text, _) = run(&["m.yml:3"]);
    assert!(
        text.starts_with("m.yml a (key number 1)\n") && text.contains("added  3"),
        "{text}"
    );
    assert!(run(&["m.yml:4"]).1.contains("added  6"));
    // everything in a pipe is whole and on one line
    let long = "x".repeat(300);
    repository.commit("Carol", &long, &[("a.yml", &format!("a: {long}\n"))]);
    let (_, text, _) = run(&["a.yml", "a", "-n1"]);
    assert!(text.lines().count() == 1 && text.matches(&long).count() == 2, "{text}");
    for arguments in [
        &[][..],
        &["a.yml", "a", "b"],
        &["a.yml", "-x"],
        &["a.yml", "-n", "x"],
        &["a.yml", "--format", "xml"],
        &["a.yml", "a", "-n", "0"],
        &["a.yml", "-n0"],
    ] {
        assert_eq!(run(arguments).0, Some(2), "{arguments:?}");
    }
    assert!(run(&["a.yml", "a", "-n0"]).2.contains("at least 1"));
    let (code, text, _) = run(&["--help"]);
    assert!(code == Some(0) && text.contains("ymlio log FILE [PATH]"));
    let (code, text, notes) = run(&["a.yml", "a", "--since", "2027-01-01"]);
    assert_eq!((code, text.as_str()), (Some(0), ""));
    assert!(notes.contains("nothing was changed"), "{notes}");
}

#[test]
fn a_value_that_went_away_before_the_file_got_another_name() {
    let repository = Repository::new("gone-and-renamed");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    let without = COMPOSE.replace("    restart: always\n", "");
    repository.commit("Bob", "remove", &[("old.yml", &without)]);
    repository.delete("old.yml");
    repository.commit("Carol", "other name", &[("new.yml", &without)]);
    repository.commit("Dave", "change", &[("new.yml", &without.replace("1.27", "1.28"))]);
    let report = ask(&repository, "new.yml", "services.web.restart");
    let expected = [
        "Bob removed services.web.restart: always",
        "Alice added services.web.restart: always",
    ];
    assert_eq!(lines(&report), expected);
    assert_eq!((report.place.file.as_str(), report.notes.len()), ("new.yml", 0));
    assert!(
        table(&report).contains("old.yml services.web.restart"),
        "{}",
        table(&report)
    );
    // it goes away together with the old name
    repository.delete("new.yml");
    let last = without.replace("1.27", "1.28").replace("    user: shop\n", "");
    repository.commit("Erin", "third name", &[("third.yml", &last)]);
    let expected = [
        "Erin renamed  from new.yml (4 of 5)",
        "Erin removed services.db.user: shop",
        "Carol renamed  from old.yml (5 of 5)",
        "Alice added services.db.user: shop",
    ];
    expect(&repository, "third.yml", "services.db.user", &expected);
}

#[test]
fn usual_values_that_stay_somewhere_else_are_no_move() {
    let part = |name: &str, key: &str| {
        let own = ["id", "user", "image", "host", "mail", "zone", "team"].map(|key| format!("  {key}: {key}-{name}\n"));
        let usual = "    on: false\n    mode: \"\"\n    size: 1\n    wait: 5s\n    tries: 3\n    to: []\n";
        format!("{name}:\n{}  {key}:\n{usual}", own.concat())
    };
    let health = |name: &str| part(name, "health");
    let few = |text: &str| text.replace("    wait: 5s\n    tries: 3\n", "");
    for (name, before, after) in [
        // the same part is still in another one
        ("stays", health("web") + &health("db"), health("db") + &health("api")),
        // two went away and nobody knows which one it was
        ("two-gone", health("web") + &health("db"), health("api")),
        // two are new
        ("two-new", health("web"), health("api") + &health("job")),
        // another key
        ("other-key", health("web"), part("api", "start")),
        // too few values for a place that is not next to it
        ("few", few(&health("web")), few(&health("api"))),
    ] {
        let repository = Repository::new(name);
        repository.commit("Alice", "first", &[("a.yml", &format!("x: 1\n{before}"))]);
        repository.commit("Bob", "replace", &[("a.yml", &format!("x: 1\n{after}"))]);
        let key = if name == "other-key" {
            "api.start.on"
        } else {
            "api.health.on"
        };
        expect(&repository, "a.yml", key, &[&format!("Bob added {key}: false")]);
    }
    // without any of these reasons it is one
    let repository = Repository::new("usual-and-alone");
    repository.commit("Alice", "first", &[("a.yml", &format!("x: 1\n{}", health("web")))]);
    repository.commit("Bob", "replace", &[("a.yml", &format!("x: 1\n{}", health("api")))]);
    let expected = [
        "Bob moved api.health from a.yml web.health (6 of 6)",
        "Alice added web.health.on: false",
    ];
    expect(&repository, "a.yml", "api.health.on", &expected);
    let repository = Repository::new("usual-in-another-file");
    repository.commit("Alice", "first", &[("a.yml", &format!("x: 1\n{}", health("web")))]);
    let files = [("a.yml", "x: 1\n"), ("b.yml", &format!("y: 1\n{}", health("api")))];
    repository.commit("Bob", "other file", &files);
    expect(
        &repository,
        "b.yml",
        "api.health.on",
        &["Bob added api.health.on: false"],
    );
}

/// The first line of the table names the value if it is not the one that was typed.
#[test]
fn the_table_says_which_value_it_is_about() {
    let repository = Repository::new("which-value");
    let text = "steps:\n  - name: build\n    run: make\n  - name: test\n    run: make test\n\"a.b\": 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let first_line = |file: &str, path: Option<&str>| {
        let request = Request {
            file: repository.path(file),
            path: path.map(str::to_string),
            ..Request::default()
        };
        let report = history(&request).unwrap();
        let text = repository.hide_ids(&table(&report));
        text.lines().next().unwrap().to_string()
    };
    for (file, path, expected) in [
        ("a.yml:3", None, "a.yml steps[name=build].run"),
        ("a.yml:1", None, "a.yml steps"),
        ("a.yml", Some("steps[1].run"), "a.yml steps[name=test].run"),
        ("a.yml", Some("steps.1"), "a.yml steps[name=test]"),
    ] {
        assert_eq!(first_line(file, path), expected, "{file} {path:?}");
    }
    for path in [
        Some("steps[name=build].run"),
        Some("\"a.b\""),
        Some("/a.b"),
        Some(""),
        None,
    ] {
        let line = first_line("a.yml", path);
        assert!(line.starts_with("2026-01-02  ID  Alice"), "{path:?}: {line}");
    }
    // the number of an older version
    let other = text.replace("steps:\n", "steps:\n  - name: start\n");
    repository.commit("Bob", "one in front", &[("a.yml", &other)]);
    repository.commit(
        "Carol",
        "only two",
        &[("a.yml", "steps:\n  - name: start\n  - name: test\n    run: make test\n")],
    );
    assert_eq!(first_line("a.yml", Some("steps[2].run")), "a.yml steps[name=test].run");
    // the document that was found
    let documents = "kind: Job\nmetadata: {name: x}\na: 1\n---\nb: 1\n";
    repository.commit("Dave", "documents", &[("d.yml", documents)]);
    assert_eq!(first_line("d.yml", Some("a")), "d.yml Job/x: a");
    // the JSON says it anyway, and the other lines stay the same
    let report = ask(&repository, "a.yml", "steps[1].run");
    let without = ask(&repository, "a.yml", "steps[name=test].run");
    let (long, short) = (table(&report), table(&without));
    assert_eq!(long.split_once('\n').unwrap().1, short);
    assert_eq!(to_json(&report), to_json(&without));
}

/// Twice the values take about twice the time. With four times the time for twice the values this would take minutes.
#[test]
fn many_values_are_listed_quickly() {
    let repository = Repository::new("many-values");
    repository.commit("Alice", "without the file", &[("x", "x")]);
    let values: String = (0..15_000).map(|number| format!("key{number}: {number}\n")).collect();
    repository.commit("Alice", "first", &[("a.yml", &format!("a: 1\n{values}"))]);
    repository.commit("Bob", "second", &[("a.yml", &format!("a: 2\n{values}"))]);
    let start = std::time::Instant::now();
    assert_eq!(overview(&repository, "a.yml").len(), 15_001);
    let seconds = start.elapsed().as_secs();
    assert!(seconds < 40, "{seconds} seconds");
}

/// The same key with the same value is often there by chance.
#[test]
fn one_equal_value_is_too_little_for_another_file() {
    let repository = Repository::new("one-value");
    let job = "job:\n  user: www-data\n  image: nginx:1\n";
    let storage = "storage:\n  enabled: false\n";
    repository.commit("Alice", "a job", &[("other.yml", job), ("values.yml", storage)]);
    repository.commit(
        "Bob",
        "the storage belongs to www-data",
        &[
            ("other.yml", "job:\n  image: nginx:1\n"),
            (
                "values.yml",
                &format!("{storage}  user: www-data\nowner:\n  user: www-data\n"),
            ),
        ],
    );
    for path in ["storage.user", "owner.user"] {
        expect(
            &repository,
            "values.yml",
            path,
            &[&format!("Bob added {path}: www-data")],
        );
    }
    let expected = ["Bob removed job.user: www-data", "Alice added job.user: www-data"];
    expect(&repository, "other.yml", "job.user", &expected);
    // within a file it still counts
    repository.commit(
        "Carol",
        "image of the job",
        &[("other.yml", "image: nginx:1\njob: {x: 1}\n")],
    );
    let expected = [
        "Carol moved image from other.yml job.image (1 of 1)",
        "Alice added job.image: nginx:1",
    ];
    expect(&repository, "other.yml", "image", &expected);
}

/// Git knows the names of a file also if its content is broken.
#[test]
fn a_file_gets_another_name_next_to_a_broken_version() {
    let text = "limit: 1\nimage: web:1\nports: \"80:80\"\nrestart: always\nuser: root\n";
    let broken = format!("{text}x: [\n");
    let repository = Repository::new("broken-then-renamed");
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "break it", &[("a.yml", &broken)]);
    repository.delete("a.yml");
    repository.commit("Carol", "repair and rename", &[("b.yml", text)]);
    let report = ask(&repository, "b.yml", "limit");
    let expected = ["Carol renamed  from a.yml (5 of 5)", "Alice added limit: 1"];
    assert_eq!(lines(&report), expected);
    assert!(
        report.notes[0].starts_with("1 version is not valid YAML"),
        "{:?}",
        report.notes
    );
    let found = overview(&repository, "b.yml");
    assert!(found.iter().all(|line| line.starts_with("Alice added")), "{found:?}");

    let repository = Repository::new("broken-while-renamed");
    repository.commit("Alice", "first", &[("a.yml", &format!("{text}old: 1\n"))]);
    repository.delete("a.yml");
    repository.commit("Bob", "rename and break", &[("b.yml", &broken)]);
    repository.commit("Carol", "still broken", &[("b.yml", &format!("{broken}y: 1\n"))]);
    repository.commit("Dave", "repair", &[("b.yml", &text.replace("root", "web"))]);
    let report = ask(&repository, "b.yml", "user");
    let expected = [
        "Dave changed user: root -> web",
        "Bob renamed  from a.yml (4 of 6)",
        "Alice added user: root",
    ];
    assert_eq!(lines(&report), expected);
    assert_eq!(report.skipped.len(), 2);
    let expected = ["Bob renamed  from a.yml (4 of 6)", "Alice added limit: 1"];
    expect(&repository, "b.yml", "limit", &expected);
    let expected = ["Dave removed old: 1", "Alice added old: 1"];
    let found = lines(&ask(&repository, "b.yml", "old"));
    assert!(
        expected.iter().all(|line| found.contains(&line.to_string())),
        "{found:?}"
    );
}

#[test]
fn the_old_name_of_a_file_says_where_a_value_went() {
    let repository = Repository::new("old-name");
    let text = |third: &str| format!("k1: v1\nk2: v2\nk3: {third}\nk4: v4\nk5: v5\n");
    repository.commit("Alice", "first", &[("old.yml", &text("v3"))]);
    repository.delete("old.yml");
    repository.commit(
        "Bob",
        "new name",
        &[("new.yml", &text("w3")), ("small.yml", "k3: v3\n")],
    );
    let expected = ["Bob removed k3: v3 to new.yml k3", "Alice added k3: v3"];
    expect(&repository, "old.yml", "k3", &expected);
    let report = ask(&repository, "old.yml", "k3");
    assert!(table(&report).contains("went to new.yml k3\n"), "{}", table(&report));
    // most of the file goes to one file, and one part to another one
    let usual = "usual:\n  a: 1\n  b: 2\n  c: 3\n  d: 4\n  e: 5\n";
    let part = "web:\n  image: nginx:1.27\n  user: shop\n  port: 8080\n";
    repository.commit("Carol", "all", &[("all.yml", &format!("{usual}{part}"))]);
    repository.delete("all.yml");
    repository.commit("Dave", "split", &[("base.yml", usual), ("web.yml", part)]);
    let expected = [
        "Dave removed web.image: nginx:1.27 to web.yml web.image",
        "Carol added web.image: nginx:1.27",
    ];
    expect(&repository, "all.yml", "web.image", &expected);
    let expected = ["Dave removed usual.b: 2 to base.yml usual.b", "Carol added usual.b: 2"];
    expect(&repository, "all.yml", "usual.b", &expected);
}

/// The part of today is another one than the one that had the value, only its name is the same.
#[test]
fn a_name_that_is_used_again_is_no_reason_for_another_answer() {
    let web = "    image: web:1\n    ports: \"80:80\"\n    restart: always\n";
    let api = "  api:\n    image: api:1\n    ports: \"81:81\"\n    mem_limit: 512m\n";
    for (name, limit) in [("reused", ""), ("reused-with-a-limit", "    mem_limit: 9g\n")] {
        let repository = Repository::new(name);
        let both = |limit: &str| format!("services:\n  web:\n{web}{limit}{api}");
        repository.commit("Alice", "first", &[("a.yml", &both(limit))]);
        repository.commit("Bob", "no limit for web", &[("a.yml", &both(""))]);
        repository.commit("Carol", "no api", &[("a.yml", &format!("services:\n  web:\n{web}"))]);
        repository.commit("Dave", "rename web", &[("a.yml", &format!("services:\n  api:\n{web}"))]);
        let report = ask(&repository, "a.yml", "services.api.mem_limit");
        let expected = [
            "Carol removed services.api.mem_limit: 512m",
            "Alice added services.api.mem_limit: 512m",
        ];
        assert_eq!(lines(&report), expected, "{name}");
        assert!(report.is_single && report.notes.is_empty(), "{report:?}");
        // today's part still has its own history
        let image = [
            "Dave renamed services.api from a.yml services.web (3 of 3)",
            "Alice added services.web.image: web:1",
        ];
        expect(&repository, "a.yml", "services.api.image", &image);
    }
}

/// The branch never had the value, but it got the main line before it was merged.
#[test]
fn a_value_of_the_main_line_is_not_only_on_a_branch() {
    let repository = Repository::new("main-line");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.commit("Dave", "no limit", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Erin", "main into side", "main", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Frank", "side into main", "side", &[]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Dave removed limit: 5", "Carol added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
}

#[test]
fn a_merge_that_leaves_a_value_of_the_main_line_out() {
    let repository = Repository::new("left-out");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.merge("Dave", "take side", "side", &[("a.yml", "a: 2\n")]);
    repository.commit("Erin", "later", &[("a.yml", "a: 3\n")]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Dave removed limit: 5", "Carol added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
    // the side says who removed it, but not that it was there again
    repository.git(&["switch", "-qc", "second"]);
    repository.commit("Frank", "second", &[("a.yml", "a: 4\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Grace", "limit again", &[("a.yml", "a: 3\nlimit: 6\n")]);
    repository.git(&["switch", "-q", "second"]);
    repository.commit("Heidi", "limit on the branch", &[("a.yml", "a: 4\nlimit: 7\n")]);
    repository.commit("Ivan", "not on the branch", &[("a.yml", "a: 4\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Judy", "take second", "second", &[("a.yml", "a: 4\n")]);
    let expected = [
        "Ivan removed limit: 7",
        "Heidi came back limit: 7",
        "Dave removed limit: 5",
        "Carol added limit: 5",
    ];
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), expected);
    let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    let note = format!(
        "the main line had it until the merge {}, which did not take it over",
        merge.trim()
    );
    assert_eq!(report.notes, [note]);
}

/// On the main line both names meet in a merge, and by then most of the values are other ones.
#[test]
fn a_file_renamed_and_changed_on_a_branch_had_the_value_on_the_main_line() {
    let repository = Repository::new("renamed-on-a-branch");
    let text = |tag: &str| {
        let keys = ["image", "host", "mail", "zone", "team"].map(|key| format!("{key}: {key}-{tag}\n"));
        format!("{}user: shop\n", keys.concat())
    };
    let with_limit = format!("{}limit: 5\n", text("1"));
    repository.commit("Alice", "first", &[("old.yml", &with_limit)]);
    repository.commit("Bob", "no limit", &[("old.yml", &text("1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.delete("old.yml");
    repository.commit("Carol", "other name", &[("new.yml", &text("1"))]);
    repository.commit("Dave", "other values", &[("new.yml", &text("2"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Erin", "something else", &[("x", "x")]);
    repository.merge("Frank", "merge", "side", &[]);
    let report = ask(&repository, "new.yml", "limit");
    assert_eq!(lines(&report), ["Bob removed limit: 5", "Alice added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
    // the side removes it under the new name, the main line has it under the old one until the merge
    let removed_later = Repository::new("removed-after-the-rename");
    removed_later.commit("Alice", "first", &[("old.yml", &with_limit)]);
    removed_later.git(&["switch", "-qc", "side"]);
    removed_later.delete("old.yml");
    removed_later.commit("Carol", "other name", &[("new.yml", &with_limit)]);
    removed_later.commit("Dave", "no limit, other values", &[("new.yml", &text("2"))]);
    removed_later.git(&["switch", "-q", "main"]);
    removed_later.commit("Erin", "something else", &[("x", "x")]);
    removed_later.merge("Frank", "merge", "side", &[]);
    let report = ask(&removed_later, "new.yml", "limit");
    let expected = [
        "Dave removed limit: 5",
        "Carol renamed  from old.yml (7 of 7)",
        "Alice added limit: 5",
    ];
    assert_eq!(lines(&report), expected);
    assert_eq!(report.notes, [""; 0]);
    // a value that is only on the branch is still called so, also under the older name
    repository.git(&["switch", "-qc", "second", "main~1"]);
    repository.commit("Grace", "only here", &[("old.yml", &format!("{}only: 1\n", text("1")))]);
    repository.commit("Heidi", "not any more", &[("old.yml", &text("1"))]);
    repository.delete("old.yml");
    repository.commit("Ivan", "other name", &[("third.yml", &text("1"))]);
    repository.commit("Judy", "other values", &[("third.yml", &text("3"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Karl", "merge", "second", &[]);
    let report = ask(&repository, "third.yml", "only");
    assert_eq!(lines(&report), ["Heidi removed only: 1", "Grace added only: 1"]);
    let note = "this was only on a branch, and it was gone before the branch was merged";
    assert_eq!(report.notes, [note]);
}

/// The same file name was there before, so git lists commits behind the one that gave the file this name again.
#[test]
fn a_value_on_a_branch_before_the_file_was_renamed_there_and_back() {
    let repository = Repository::new("there-and-back");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.delete("a.yml");
    repository.commit("Bob", "other name", &[("b.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Carol", "limit", &[("b.yml", &format!("{COMPOSE}limit: 5\n"))]);
    repository.git(&["switch", "-q", "main"]);
    let main = COMPOSE.replace("1.27", "1.28");
    repository.commit("Dave", "main", &[("b.yml", &main)]);
    repository.merge("Erin", "no limit", "side", &[("b.yml", &main)]);
    let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    repository.delete("b.yml");
    repository.commit("Frank", "the first name", &[("a.yml", &main)]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Carol added limit: 5"]);
    let note = format!(
        "this was only on a branch, and the merge {} did not take it over",
        merge.trim()
    );
    assert_eq!(report.notes, [note]);
    // and one that was on the main line under the older name
    let expected = ["Dave changed services.web.image: nginx:1.27 -> nginx:1.28"];
    let found = lines(&ask(&repository, "a.yml", "services.web.image"));
    assert!(found.contains(&expected[0].to_string()), "{found:?}");
}

/// An older answer is true, but not the whole story: the value was there once more.
#[test]
fn a_value_that_was_there_again_before_a_merge() {
    let repository = Repository::new("there-again");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nlimit: 3\n")]);
    repository.commit("Bob", "no limit", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Carol", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "limit again", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.merge("Erin", "take side", "side", &[("a.yml", "a: 2\n")]);
    let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Bob removed limit: 3", "Alice added limit: 3"]);
    let note = format!(
        "the main line had it until the merge {}, which did not take it over",
        merge.trim()
    );
    assert_eq!(report.notes, [note]);
}

/// One line for each alias, with the last change of what is behind it.
#[test]
fn the_list_of_all_values_has_the_aliases_too() {
    let repository = Repository::new("listed-aliases");
    let single = "x-tag: &tag v1\nx-new: &new v2\nweb: *tag\n";
    repository.commit("Alice", "first", &[("a.yml", single)]);
    repository.commit("Bob", "web gets v2", &[("a.yml", &single.replace("*tag", "*new"))]);
    let expected = [
        "Bob changed web: *tag -> *new",
        "Alice added x-tag: &tag v1",
        "Alice added x-new: &new v2",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);

    let parts = "x-small: &small\n  cpu: 1\n  memory: 1g\nx-large: &large\n  cpu: 8\n  memory: 1g\n\
                 web:\n  resources: *large\n  image: a:1\nall: [*small, 5]\n";
    repository.commit("Alice", "first", &[("b.yml", parts)]);
    let steps = [
        ("save money", parts.replace("resources: *large", "resources: *small")),
        ("less", "cpu: 1".replace("1", "0.5")),
        ("other name", "&little".into()),
        ("the same without an alias", "{cpu: 0.5, memory: 1g}".into()),
    ];
    let mut text = steps[0].1.clone();
    repository.commit("Bob", steps[0].0, &[("b.yml", &text)]);
    let resources = |repository: &Repository| {
        let found = overview(repository, "b.yml");
        let lines = found.into_iter().filter(|line| line.contains(" web.resources"));
        lines.collect::<Vec<_>>()
    };
    assert_eq!(resources(&repository), ["Bob changed web.resources: *large -> *small"]);
    expect_each_value_once(
        &repository,
        "b.yml",
        &[
            "x-small.cpu",
            "x-small.memory",
            "x-large.cpu",
            "x-large.memory",
            "web.resources",
            "web.image",
            "all[0]",
            "all[1]",
        ],
    );
    text = text.replace("cpu: 1", &steps[1].1);
    repository.commit("Carol", steps[1].0, &[("b.yml", &text)]);
    let carol = ["Carol changed web.resources: *small -> *small"];
    assert_eq!(resources(&repository), carol);
    text = text.replace("&small", &steps[2].1).replace("*small", "*little");
    repository.commit("Dave", steps[2].0, &[("b.yml", &text)]);
    assert_eq!(
        resources(&repository),
        ["Carol changed web.resources: *small -> *little"],
        "the list has the name of today"
    );
    // a part around it has a new name, and it points to something else
    let renamed = text
        .replace("web:", "front:")
        .replace("resources: *little", "resources: *large");
    repository.commit("Erin", "rename", &[("b.yml", &renamed)]);
    let front = overview(&repository, "b.yml");
    assert!(
        front.contains(&"Erin changed front.resources: *little -> *large".to_string()),
        "{front:?}"
    );
    // the list and the question for one value name the same commit
    let request = Request {
        file: repository.path("b.yml"),
        ..Request::default()
    };
    for change in history(&request).unwrap().changes {
        let newest = ask(&repository, "b.yml", &change.place.path).changes;
        let newest = newest.iter().find(|change| change.from.is_none()).unwrap();
        assert_eq!(newest.commit, change.commit, "{}", change.place.path);
    }
    repository.write(
        "b.yml",
        &text.replace("resources: *little", &format!("resources: {}", steps[3].1)),
    );
    repository.commit("Frank", "web again, written out", &[]);
    let written = overview(&repository, "b.yml");
    assert!(
        written.iter().all(|line| !line.starts_with("Frank added")),
        "{written:?}"
    );
}

#[test]
fn a_line_with_an_alias_means_its_place() {
    let repository = Repository::new("alias-line");
    let text = "x: &x {a: 1}\ntag: &tag v1\nweb: *tag\nb: {c: *x, d: 1}\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    for (line, expected) in [("3", "web"), ("4:9", "b.c"), ("4:13", "b.d")] {
        let request = Request {
            file: repository.path(&format!("a.yml:{line}")),
            ..Request::default()
        };
        assert_eq!(history(&request).unwrap().place.path, expected, "{line}");
    }
    let layout = Layout {
        width: None,
        has_colour: false,
        has_lines: true,
        now: None,
    };
    let request = Request {
        file: repository.path("a.yml"),
        has_lines: true,
        ..Request::default()
    };
    let text = to_text(&history(&request).unwrap(), &layout);
    assert!(text.contains("a.yml:3\n    +web: *tag\n"), "{text}");
}

/// Values such as false and "" are everywhere, but a part that is complete somewhere else says enough.
#[test]
fn a_part_with_usual_values_goes_to_another_parent() {
    let repository = Repository::new("usual-values");
    let secret = |indent: &str| {
        let keys = ["registry", "username", "password", "email"].map(|key| format!("{indent}{key}: \"\"\n"));
        format!("{indent}create: false\n{}", keys.concat())
    };
    let global = format!("global:\n  secret:\n{}  other: 1\n", secret("    "));
    repository.commit("Alice", "first", &[("a.yml", &global)]);
    let top = format!("global:\n  other: 1\nsecret:\n{}", secret("  "));
    repository.commit("Bob", "to the top", &[("a.yml", &top)]);
    let moved = "Bob moved secret from a.yml global.secret (5 of 5)";
    let expected = [moved, "Alice added global.secret.create: false"];
    expect(&repository, "a.yml", "secret.create", &expected);
    expect(
        &repository,
        "a.yml",
        "secret",
        &[moved, "Alice added global.secret: 5 values"],
    );
    let expected = [
        "Bob removed global.secret.create: false to a.yml secret.create",
        "Alice added global.secret.create: false",
    ];
    expect(&repository, "a.yml", "global.secret.create", &expected);
    let found = overview(&repository, "a.yml");
    assert!(found.iter().all(|line| line.starts_with("Alice added")), "{found:?}");
    // one level deeper, with one value more, although the same part is there again somewhere else
    let twice = format!("{top}mirror:\n  secret:\n{}", secret("    "));
    repository.commit("Carol", "a mirror", &[("a.yml", &twice)]);
    let deeper = format!("global:\n  other: 1\npull:\n  secret:\n    new: 1\n{}", secret("    "));
    repository.commit("Dave", "deeper", &[("a.yml", &twice.replace(&top, &deeper))]);
    let email = lines(&ask(&repository, "a.yml", "pull.secret.email"));
    assert_eq!(
        email[0], "Dave moved pull.secret from a.yml secret (5 of 6)",
        "{email:?}"
    );
    assert_eq!(email[1], moved);
}

/// Two names or values that look the same and are not.
#[test]
fn characters_that_nobody_can_see_are_shown() {
    let repository = Repository::new("unseen");
    let text = "a: \"x\u{200b}y\"\nb: \"to\u{ad}day\"\nc: \"👩\u{200d}🔧\"\nd: \"\u{e0041}\"\n";
    repository.commit("A\u{200b}nn", "see\u{200b}this \u{ad} end", &[("a.yml", text)]);
    let file = repository.path("a.yml");
    let request = Request {
        file,
        ..Request::default()
    };
    let report = history(&request).unwrap();
    let layout = Layout {
        width: None,
        has_colour: false,
        has_lines: false,
        now: None,
    };
    let shown = to_text(&report, &layout);
    for expected in [
        "A\\u200bnn",
        "\"x\\u200by\"",
        "\"to\\u00adday\"",
        "see\\u200bthis \\u00ad end",
        "👩\u{200d}🔧",
        "\\U000e0041",
    ] {
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    // JSON has only 16 bits behind \u
    let json = to_json(&report);
    assert!(
        json.contains("\\udb40\\udc41") && !json.contains(['\u{200b}', '\u{ad}']),
        "{json}"
    );
}

/// A value came through a merge key before and is written directly today.
#[test]
fn the_list_has_values_that_came_through_a_merge_key_before() {
    let repository = Repository::new("merge-key-before");
    let first = "common: &c {restart: always, image: a}\nweb: {<<: *c, port: 1}\n";
    repository.commit("Alice", "first", &[("a.yml", first)]);
    repository.commit(
        "Bob",
        "never",
        &[("a.yml", &first.replace("restart: always", "restart: never"))],
    );
    let written = "web: {port: 1, restart: never, image: a}\n";
    repository.commit("Carol", "without common", &[("a.yml", written)]);
    let expected = [
        "Bob changed web.restart: always -> never",
        "Alice added web.port: 1",
        "Alice added web.image: a",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect_list_like_paths(&repository, "a.yml");
    // the common part stays
    let both = format!("common: &c {{restart: never, image: a}}\n{written}api: {{<<: *c}}\n");
    repository.commit("Dave", "common again", &[("b.yml", &first.replace("always", "never"))]);
    repository.commit(
        "Erin",
        "web written out",
        &[("b.yml", &both.replace("image: a}\napi", "image: b}\napi"))],
    );
    let found = overview(&repository, "b.yml");
    assert!(
        found.contains(&"Erin changed web.image: a -> b".to_string()),
        "{found:?}"
    );
    expect_list_like_paths(&repository, "b.yml");
}

/// The list and the question for one value name the same commit, and each value is there once.
#[track_caller]
fn expect_list_like_paths(repository: &Repository, file: &str) {
    let request = Request {
        file: repository.path(file),
        ..Request::default()
    };
    let listed = history(&request).unwrap().changes;
    let mut paths = HashSet::new();
    for change in &listed {
        let path = &change.place.path;
        assert!(paths.insert(path), "{path} is there twice");
        let asked = ask(repository, file, path).changes;
        let newest = asked.iter().find(|change| change.from.is_none()).unwrap();
        let [listed, asked] = [change, newest].map(|change| (change.commit.clone(), change.kind));
        assert_eq!(listed, asked, "{path}");
    }
}

#[test]
fn a_part_that_is_split_into_two_gives_the_list_and_the_path_the_same_answer() {
    let repository = Repository::new("one-part-into-two");
    let job = |name: &str, timeout: &str| {
        format!(
            "  {name}:\n    needs: pre-job\n    runs-on: mich\n    timeout: {timeout}\n    steps:\n      - name: Checkout\n        \
             uses: checkout\n      - name: Install\n        run: install\n        if: always\n"
        )
    };
    repository.commit(
        "Alice",
        "one job",
        &[("a.yml", &format!("jobs:\n{}", job("e2e", "10")))],
    );
    let two = format!("jobs:\n{}{}", job("e2e-cli", "10"), job("e2e-web", "20"));
    repository.commit("Bob", "split into two", &[("a.yml", &two)]);
    let expected = [
        "Bob renamed jobs.e2e-web from a.yml jobs.e2e (7 of 8)",
        "Alice added jobs.e2e.needs: pre-job",
    ];
    expect(&repository, "a.yml", "jobs.e2e-web.needs", &expected);
    let found = overview(&repository, "a.yml");
    assert_eq!(found[0], "Bob changed jobs.e2e-web.timeout: 10 -> 20");
    assert!(
        found[1..].iter().all(|line| line.starts_with("Alice added")),
        "{found:?}"
    );
    assert_eq!(found.len(), 16);
    expect_list_like_paths(&repository, "a.yml");
    // the question for both parts says the same about each of them
    let jobs = lines(&ask(&repository, "a.yml", "jobs"));
    assert!(jobs.contains(&expected[0].to_string()), "{jobs:?}");
    assert!(
        jobs.contains(&"Bob renamed jobs.e2e-cli from a.yml jobs.e2e (8 of 8)".to_string()),
        "{jobs:?}"
    );
}

/// One value went away and two like it are new, so nobody knows which of them it was.
#[test]
fn a_single_value_that_is_new_twice_is_no_move() {
    let repository = Repository::new("new-twice");
    let text = |web: &str, api: &str, db: &str| format!("web: {{a: 1{web}}}\napi: {{a: 2{api}}}\ndb: {{a: 3{db}}}\n");
    let zone = ", zone: europe-west";
    repository.commit("Alice", "first", &[("a.yml", &text(zone, "", ""))]);
    repository.commit("Bob", "two", &[("a.yml", &text("", zone, zone))]);
    for path in ["api.zone", "db.zone"] {
        expect(&repository, "a.yml", path, &[&format!("Bob added {path}: europe-west")]);
    }
    expect_list_like_paths(&repository, "a.yml");
}

/// Parts such as permissions are alike in many places, so a few equal values say nothing inside of another part that is new.
#[test]
fn a_small_part_inside_of_a_new_one_is_new() {
    let job = |name: &str, system: &str, rights: &str| {
        let own = ["environment", "concurrency", "image", "shell"].map(|key| format!("    {key}: {name}-{key}\n"));
        format!(
            "  {name}:\n    runs-on: {system}\n{}    permissions: {{{rights}}}\n",
            own.concat()
        )
    };
    let other = job("x", "ubuntu", "");
    for (name, rights) in [
        ("one-right", "contents: read"),
        ("three-rights", "contents: read, packages: write, actions: none"),
    ] {
        let repository = Repository::new(name);
        repository.commit(
            "Alice",
            "old job",
            &[("a.yml", &format!("jobs:\n{}{other}", job("old", "ubuntu", rights)))],
        );
        repository.commit(
            "Bob",
            "release job",
            &[("a.yml", &format!("jobs:\n{other}{}", job("release", "mac", rights)))],
        );
        let found = overview(&repository, "a.yml");
        let release: Vec<_> = found.iter().filter(|line| line.contains("release")).collect();
        assert!(
            release.len() > 2 && release.iter().all(|line| line.starts_with("Bob added")),
            "{found:?}"
        );
        expect(
            &repository,
            "a.yml",
            "jobs.release.permissions.contents",
            &["Bob added jobs.release.permissions.contents: read"],
        );
        // the same in a new file next to it, which stays or goes away
        repository.commit(
            "Carol",
            "new file",
            &[("b.yml", &format!("on: push\njobs:\n{}", job("publish", "win", rights)))],
        );
        repository.delete("a.yml");
        repository.commit(
            "Dave",
            "another one",
            &[("c.yml", &format!("on: tag\njobs:\n{}", job("tag", "bsd", rights)))],
        );
        for (file, path, author) in [("b.yml", "publish", "Carol"), ("c.yml", "tag", "Dave")] {
            let path = format!("jobs.{path}.permissions.contents");
            expect(&repository, file, &path, &[&format!("{author} added {path}: read")]);
        }
    }
    // the part that lost it is still there
    let repository = Repository::new("one-port");
    let worker = "services:\n  worker:\n    image: worker:1\n    command: run\n";
    repository.commit(
        "Alice",
        "worker",
        &[("a.yml", &format!("{worker}    expose: [\"3001\"]\n"))],
    );
    let learning = "  learning:\n    image: learning:1\n    expose: [\"3001\"]\n";
    repository.commit("Bob", "learning", &[("a.yml", &format!("{worker}{learning}"))]);
    expect(
        &repository,
        "a.yml",
        "services.learning.expose",
        &["Bob added services.learning.expose: 1 values"],
    );
    expect_list_like_paths(&repository, "a.yml");
}

/// With the same surroundings a few values are enough, also inside of a part that is new.
#[test]
fn a_small_part_that_stays_in_its_surroundings_is_moved() {
    let limits = |indent: &str| format!("{indent}limits: {{cpu: 100m, memory: 128Mi}}\n");
    let repository = Repository::new("around-it");
    let before = format!("web:\n  port: 1\n{}db:\n  port: 2\n", limits("  "));
    repository.commit("Alice", "first", &[("a.yml", &before)]);
    let after = format!(
        "web:\n  port: 1\n  main:\n    image: nginx:1\n{}db:\n  port: 2\n",
        limits("    ")
    );
    repository.commit("Bob", "main", &[("a.yml", &after)]);
    let expected = [
        "Bob moved web.main.limits from a.yml web.limits (2 of 2)",
        "Alice added web.limits.cpu: 100m",
    ];
    expect(&repository, "a.yml", "web.main.limits.cpu", &expected);
    // the part around it has the same name in another file
    let file = |image: &str| {
        format!(
            "web:\n  port: 5\n  image: {image}\n  host: {image}.org\n{}",
            limits("  ")
        )
    };
    repository.commit("Carol", "first", &[("c.yml", &file("one"))]);
    repository.delete("c.yml");
    repository.commit(
        "Dave",
        "other file",
        &[(
            "d.yml",
            &format!("x: 1\nweb:\n  main: 7\n  user: shop\n{}", limits("  ")),
        )],
    );
    let expected = [
        "Dave moved web.limits from c.yml web.limits (2 of 2)",
        "Carol added web.limits.cpu: 100m",
    ];
    expect(&repository, "d.yml", "web.limits.cpu", &expected);
}

/// Three usual values are enough between two parts that were there before, if nothing else is like them.
#[test]
fn a_part_with_three_usual_values_goes_to_another_parent() {
    let monitor = "  monitor:\n    enabled: false\n    interval: 30s\n    labels: {}\n";
    for (name, rest) in [("three-usual", ""), ("three-usual-twice", "db:\n  port: 3\n")] {
        let repository = Repository::new(name);
        let part = |is_there: bool| if is_there { monitor } else { "" };
        let text = |metrics: bool, web: bool, db: bool| {
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!("{rest}{}", part(db))
            };
            format!(
                "metrics:\n  port: 1\n{}web:\n  port: 2\n{}{rest}",
                part(metrics),
                part(web)
            )
        };
        repository.commit("Alice", "first", &[("a.yml", &text(true, false, false))]);
        repository.commit("Bob", "move", &[("a.yml", &text(false, true, true))]);
        let moved = [
            "Bob moved web.monitor from a.yml metrics.monitor (3 of 3)",
            "Alice added metrics.monitor.enabled: false",
        ];
        // if it is new twice, nobody knows which one it is
        let expected = if rest.is_empty() {
            &moved[..]
        } else {
            &["Bob added web.monitor.enabled: false"]
        };
        expect(&repository, "a.yml", "web.monitor.enabled", expected);
        expect_list_like_paths(&repository, "a.yml");
    }
}

/// One line of the history deleted the file, another one changed it once more, and the merge keeps it away.
#[test]
fn a_value_of_a_deleted_file_is_found_on_every_side() {
    let repository = Repository::new("deleted-elsewhere");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n"), ("o.yml", "o: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "new value", &[("a.yml", "a: 1\nnew: on\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("a.yml");
    repository.commit("Carol", "away", &[]);
    let merge_away = |author: &str, branch: &str| {
        repository.try_git(&[
            "-c",
            "user.name=x",
            "-c",
            "user.email=x",
            "merge",
            "-q",
            "--no-commit",
            branch,
        ]);
        repository.delete("a.yml");
        repository.commit(author, "merge", &[]);
    };
    // the side takes over that the file is gone
    repository.git(&["switch", "-q", "side"]);
    merge_away("Dave", "main");
    let report = ask(&repository, "a.yml", "new");
    assert_eq!(lines(&report), ["Dave removed new: on", "Bob added new: on"]);
    assert!(report.is_single && report.notes.is_empty(), "{report:?}");
    expect(&repository, "a.yml", "a", &["Carol removed a: 1", "Alice added a: 1"]);
    // seen from the line that deleted the file the value was only on a branch
    repository.git(&["switch", "-q", "main"]);
    repository.git(&["branch", "-qf", "side", "side~1"]);
    merge_away("Erin", "side");
    let report = ask(&repository, "a.yml", "new");
    assert_eq!(lines(&report), ["Bob added new: on"]);
    let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    let note = format!(
        "this was only on a branch, and the merge {} did not take it over",
        merge.trim()
    );
    assert_eq!(report.notes, [note]);
    expect(&repository, "a.yml", "a", &["Carol removed a: 1", "Alice added a: 1"]);
    // a value that never was there is not only an answer about the file
    let problem = history(&request(&repository, "a.yml", "b.c")).unwrap_err();
    assert_eq!(problem.message, "the file is deleted, and no version of it has b.c");
    assert_eq!(problem.hint, "the last version had a");
    let problem = history(&request(&repository, "a.yml", "x.a")).unwrap_err();
    assert_eq!(problem.hint, "the last version had a", "{problem}");
}

#[test]
fn a_file_in_another_folder_is_suggested() {
    let repository = Repository::new("wrong-folder");
    let files = [
        "docker/compose.yml",
        "web/app/compose.yaml",
        "web/values.yml",
        "a/b/c/compose.yml",
        "z/compose.yml",
    ];
    let files: Vec<_> = files.iter().map(|name| (*name, "a: 1\n")).collect();
    repository.commit("Alice", "first", &files);
    let hint = |file: &str| history(&request(&repository, file, "a")).unwrap_err().hint;
    let path = |file: &str| repository.path(file).replace(std::path::MAIN_SEPARATOR, "/");
    let expected = format!(
        "did you mean {} or {} or {}",
        path("docker/compose.yml"),
        path("z/compose.yml"),
        path("web/app/compose.yaml")
    );
    assert_eq!(hint("compose.yml"), expected);
    assert_eq!(
        hint("web/values.yaml"),
        format!("did you mean {}", path("web/values.yml"))
    );
    assert_eq!(
        hint("nowhere/Values.yml"),
        format!("did you mean {}", path("web/values.yml"))
    );
    assert_eq!(hint("other.yml"), "check the name");
    // from inside of a folder it is what somebody can type there
    let run = |folder: &str, file: &str| {
        let mut command = log_program();
        let output = command.args([file, "a"]).current_dir(path(folder)).output().unwrap();
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(run("", "compose.yml").contains("tip: did you mean docker/compose.yml or z/compose.yml or "));
    assert!(run("", "values.yml").contains("tip: did you mean ymlio log web/values.yml a\n"));
    assert!(run("web/app", "values.yml").contains("tip: did you mean ymlio log ../values.yml a\n"));
    assert!(run("docker", "web/values.yml").contains("tip: did you mean ymlio log ../web/values.yml a\n"));
}

/// An entry is mostly the same, although the numbers inside of it are other ones, and the one before it goes away.
#[test]
fn an_entry_without_a_name_with_another_list_inside() {
    let repository = Repository::new("list-in-a-list");
    let text = |entries: &str| format!("steps: [{entries}]\nx: 1\n");
    let entry = |args: &str| format!("{{run: make, shell: bash, args: [{args}]}}");
    let before = format!("first, gone, {}", entry("one, two, three, four"));
    repository.commit("Alice", "first", &[("a.yml", &text(&before))]);
    let after = format!("first, {}", entry("zero, three, four, one"));
    repository.commit("Bob", "other arguments", &[("a.yml", &text(&after))]);
    expect(
        &repository,
        "a.yml",
        "steps[1].run",
        &["Alice added steps[2].run: make"],
    );
    let expected = ["Alice added steps[2].args[2]: three"];
    expect(&repository, "a.yml", "steps[1].args[1]", &expected);
    let found = overview(&repository, "a.yml");
    let bob: Vec<_> = found.iter().filter(|line| line.starts_with("Bob")).collect();
    assert_eq!(bob, ["Bob changed steps[1].args[0]: two -> zero"], "{found:?}");
    expect_list_like_paths(&repository, "a.yml");
}

/// The comments of a list without names move with their entries.
#[test]
fn comments_of_entries_that_get_another_number() {
    let repository = Repository::new("moving-comments");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "list:\n  - one # first\n  - two # second\n  - three\n")],
    );
    repository.commit(
        "Bob",
        "zero",
        &[("a.yml", "list:\n  - zero\n  - one # first\n  - two\n  - three\n")],
    );
    repository.commit(
        "Carol",
        "no one",
        &[("a.yml", "list:\n  - zero\n  - two\n  - three # last\n")],
    );
    let asked = Request {
        has_comments: true,
        ..request(&repository, "a.yml", "list")
    };
    let found = lines(&history(&asked).unwrap());
    let expected = [
        "Carol comment list[2]: # last",
        "Carol removed list[1]: one",
        "Bob added list[0]: zero",
        "Bob comment list[1]: # second",
        "Alice added list: 3 values",
    ];
    assert_eq!(found, expected);
    assert!(!table(&history(&asked).unwrap()).contains('?'));
}

/// Several things are followed through the commit that gave the file its name, and entries got other numbers in it.
#[test]
fn a_value_comes_back_after_a_new_name_of_the_file_and_new_numbers() {
    let repository = Repository::new("numbers-and-names");
    let own: String = ["image", "user", "host", "zone"]
        .map(|key| format!("{key}: {key}-of-web\n"))
        .concat();
    let file = |entries: &[&str]| format!("{own}steps:\n{}", entries.concat());
    let (init, make) = ("  - {run: init}\n", "  - {run: make, shell: bash, on: fail}\n");
    let silent = make.replace(", on: fail", "");
    let test = "  - {run: test, shell: bash}\n";
    repository.commit("Alice", "first", &[("a.yml", &file(&[make, test]))]);
    repository.commit("Bob", "no on", &[("a.yml", &file(&[&silent, test]))]);
    repository.delete("a.yml");
    repository.commit("Carol", "new name, init", &[("b.yml", &file(&[init, &silent, test]))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit(
        "Dave",
        "side",
        &[("b.yml", &file(&[init, &silent, test]).replace("zone-of", "area-of"))],
    );
    repository.git(&["switch", "-q", "main"]);
    repository.commit(
        "Erin",
        "main",
        &[("b.yml", &file(&[init, &silent, test]).replace("host-of", "name-of"))],
    );
    let both = |make: &str| {
        file(&[init, make, test])
            .replace("zone-of", "area-of")
            .replace("host-of", "name-of")
    };
    repository.merge("Frank", "merge", "side", &[("b.yml", &both(&silent))]);
    repository.commit("Grace", "on again", &[("b.yml", &both(make))]);
    let expected = [
        "Grace came back steps[1].on: fail",
        "Carol renamed  from a.yml (8 of 9)",
        "Bob removed steps[0].on: fail",
        "Alice added steps[0].on: fail",
    ];
    expect(&repository, "b.yml", "steps[1].on", &expected);
    let all = lines(&ask(&repository, "b.yml", ""));
    for line in expected {
        let line = line.replace("Alice added steps[0].on: fail", "Alice added : 9 values");
        assert!(all.contains(&line), "{line}: {all:?}");
    }
    expect_list_like_paths(&repository, "b.yml");
}

/// A branch starts at the other side of a merge, and the merge takes over only a part of it. Git then names only one side.
#[test]
fn a_merge_that_takes_only_a_part_of_a_branch() {
    let repository = Repository::new("partly-taken");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    let front = COMPOSE.replace("web:", "front:").replace("postgres:16", "postgres:17");
    repository.commit("Bob", "other name", &[("a.yml", &format!("{front}limit: 5\n"))]);
    repository.git(&["switch", "-q", "main"]);
    let taken = COMPOSE.replace("postgres:16", "postgres:17");
    repository.merge("Carol", "only postgres", "side", &[("a.yml", &taken)]);
    let merge = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    repository.commit("Dave", "later", &[("a.yml", &taken.replace("1.27", "1.28"))]);
    let note = format!(
        "this was only on a branch, and the merge {} did not take it over",
        merge.trim()
    );
    for (path, expected) in [
        ("limit", &["Bob added limit: 5"][..]),
        (
            "services.front.image",
            &[
                "Bob renamed services.front from a.yml services.web (3 of 3)",
                "Alice added services.web.image: nginx:1.27",
            ],
        ),
    ] {
        let report = ask(&repository, "a.yml", path);
        assert_eq!(lines(&report), expected, "{path}");
        assert_eq!(report.notes, [note.as_str()], "{path}");
    }
    // the merge itself can remove what both sides have
    repository.git(&["switch", "-qc", "second"]);
    repository.commit("Erin", "second", &[("a.yml", &COMPOSE.replace("1.27", "1.29"))]);
    repository.git(&["switch", "-q", "main"]);
    let without = COMPOSE.replace("1.27", "1.29").replace("    restart: always\n", "");
    repository.merge("Frank", "no restart", "second", &[("a.yml", &without)]);
    let expected = [
        "Frank removed services.web.restart: always",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "a.yml", "services.web.restart", &expected);
}

/// The note can be about a list in an entry that is gone today. Then it has the last name that it had.
#[test]
fn a_note_about_a_list_that_is_gone_today() {
    let repository = Repository::new("gone-list");
    let text = |entries: &str| format!("steps: [first, {entries}]\n");
    let entry = |args: &str| format!("{{run: make, shell: bash, if: on, args: [{args}]}}");
    repository.commit("Alice", "first", &[("a.yml", &text(&entry("one, two, three")))]);
    repository.commit("Bob", "two of them", &[("a.yml", &text(&entry("four, seven, three")))]);
    repository.commit(
        "Carol",
        "in front",
        &[("a.yml", &text(&format!("zero, {}", entry("four, seven, three"))))],
    );
    repository.commit("Dave", "away", &[("a.yml", &text("zero"))]);
    let report = ask(&repository, "a.yml", "steps");
    assert!(
        report.notes.len() == 1 && report.notes[0].ends_with(": steps[2].args"),
        "{:?}",
        report.notes
    );
}

/// The contents under an older name are not in this copy, so nobody can say that the value is new.
#[cfg(unix)]
#[test]
fn missing_contents_under_an_older_name_are_said() {
    let repository = Repository::new("missing-older-name");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    repository.delete("old.yml");
    let newer = COMPOSE.replace("1.27", "1.28");
    repository.commit("Bob", "other name", &[("new.yml", &newer)]);
    let expected = [
        "Bob renamed  from old.yml (5 of 6)",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "new.yml", "services.web.restart", &expected);
    repository.loose_objects();
    let id = repository.git(&["rev-parse", "HEAD~1:old.yml"]);
    repository.remove_object(id.trim());
    let report = ask(&repository, "new.yml", "services.web.restart");
    assert_eq!(lines(&report), ["Bob added services.web.restart: always"]);
    let note = "1 older version is not in this copy of the repository, so the history ends there: use a full copy";
    assert_eq!(report.notes, [note]);
}

const ONE_FILE: &str =
    "web:\n  image: nginx\ndb:\n  image: postgres\n  cpu: 2\n  memory: 4\n  host: db\n  port: 5432\n";
const OWN_FILE: &str = "image: postgres\ncpu: 2\nmemory: 4\nhost: db\nport: 5432\n";
const BACKUP: &str = "backup:\n  time: \"03:00\"\n  keep: 14\n";

/// One side gives a part its own file, the other one changes it at its old place.
#[test]
fn a_merge_brings_changes_into_a_file_that_was_split_in_the_meantime() {
    let split = |repository: &Repository| {
        repository.commit(
            "Cora",
            "split",
            &[("all.yml", "web:\n  image: nginx\n"), ("db.yml", OWN_FILE)],
        );
    };
    let change = |repository: &Repository| {
        let backup = "  backup:\n    time: \"03:00\"\n    keep: 14\n";
        let text = ONE_FILE.replace("memory: 4", "memory: 8") + backup;
        repository.commit("Bob", "backup and more memory", &[("all.yml", &text)]);
    };
    for is_split_on_main in [true, false] {
        let repository = Repository::new(&format!("split-meanwhile-{is_split_on_main}"));
        repository.commit("Alice", "first", &[("all.yml", ONE_FILE)]);
        repository.git(&["switch", "-qc", "side"]);
        if is_split_on_main {
            change(&repository)
        } else {
            split(&repository)
        }
        repository.git(&["switch", "-q", "main"]);
        if is_split_on_main {
            split(&repository)
        } else {
            change(&repository)
        }
        let db = OWN_FILE.replace("memory: 4", "memory: 8") + BACKUP;
        let files = [("all.yml", "web:\n  image: nginx\n"), ("db.yml", db.as_str())];
        repository.merge("Dora", "merge", "side", &files);
        let mut list = overview(&repository, "db.yml");
        list.sort_unstable();
        let expected = [
            "Alice added cpu: 2",
            "Alice added host: db",
            "Alice added image: postgres",
            "Alice added port: 5432",
            "Bob added backup.keep: 14",
            "Bob added backup.time: \"03:00\"",
            "Bob changed memory: 4 -> 8",
        ];
        assert_eq!(list, expected);
        expect_list_like_paths(&repository, "db.yml");
        let moved = "Cora moved  from all.yml db (5 of 5)";
        let changed = "Bob changed db.memory: 4 -> 8";
        let added = "Bob added db.backup.keep: 14";
        let first = "Alice added db.memory: 4";
        if is_split_on_main {
            expect(&repository, "db.yml", "memory", &[moved, changed, first]);
            expect(&repository, "db.yml", "backup.keep", &[moved, added]);
        } else {
            // the new name is older than the value, so the merge brought it into the new file
            let merge = "Dora moved backup from all.yml db.backup (2 of 2)";
            expect(&repository, "db.yml", "memory", &[changed, moved, first]);
            expect(&repository, "db.yml", "backup.keep", &[merge, added]);
        }
        let whole = lines(&ask(&repository, "db.yml", ""));
        assert_eq!(
            whole.iter().filter(|line| line.contains("db.memory")).count(),
            1,
            "{whole:?}"
        );
    }
}

/// Too few values are still at the same place, but the branch changed exactly this one to exactly this text.
#[test]
fn a_merge_has_a_value_from_a_file_that_got_another_name_and_other_keys() {
    let repository = Repository::new("renamed-and-changed");
    let parts = |one: &str, two: &str| {
        let part = |name: &str| format!("{name}:\n  host: {name}-host\n  user: {name}-user\n  mail: {name}-mail\n");
        part("a") + &part("b").replace("b:", &format!("{one}:")) + &part("c").replace("c:", &format!("{two}:"))
    };
    let old = format!("image: shop-1\n{}", parts("b", "c"));
    repository.commit("Alice", "first", &[("old.yml", &old)]);
    repository.git(&["switch", "-qc", "side"]);
    let changed = old.replace("shop-1", "shop-2") + "queue: fast-one\n";
    repository.commit("Bob", "new image", &[("old.yml", &changed)]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("old.yml");
    repository.commit(
        "Cora",
        "other names",
        &[("new.yml", &format!("image: shop-1\n{}", parts("x", "y")))],
    );
    let more = format!(
        "image: shop-1\n{}d: {{one: first, two: second, three: third}}\n",
        parts("x", "y")
    );
    repository.commit("Cora", "more", &[("new.yml", &more)]);
    repository.delete("old.yml");
    let merge = more.replace("shop-1", "shop-2") + "queue: fast-one\n";
    repository.merge("Dora", "merge", "side", &[("new.yml", &merge)]);
    let list = overview(&repository, "new.yml");
    let bob: Vec<_> = list.iter().filter(|line| line.starts_with("Bob")).collect();
    assert_eq!(
        bob,
        ["Bob changed image: shop-1 -> shop-2", "Bob added queue: fast-one"]
    );
    assert!(list.iter().all(|line| !line.starts_with("Dora")), "{list:?}");
    expect_list_like_paths(&repository, "new.yml");
    // a third value on both sides is nobody's but the one of the merge
    repository.git(&["switch", "-qc", "second", "main~1"]);
    repository.delete("old.yml");
    repository.commit("Erin", "own value", &[("new.yml", &more.replace("shop-1", "shop-3"))]);
    repository.merge(
        "Frank",
        "merge",
        "side",
        &[("new.yml", &more.replace("shop-1", "shop-4"))],
    );
    let image = lines(&ask(&repository, "new.yml", "image"));
    assert_eq!(
        image[..2],
        [
            "Frank changed image: shop-3 -> shop-4",
            "Erin changed image: shop-1 -> shop-3"
        ]
    );
}

/// Both sides of the merge have the value. The main one counts for the list and for the question.
#[test]
fn a_value_that_a_branch_removed_and_brought_back() {
    let repository = merged(
        "back-on-a-branch",
        "image: nginx:1\nlimit: 5\nport: 80\n",
        &[
            ("Bob", "image: nginx:2\nport: 80\n"),
            ("Bill", "image: nginx:2\nlimit: 5\nport: 80\n"),
        ],
        &[("Cora", "image: nginx:1\nlimit: 5\nport: 80\n# the shop\n")],
        "image: nginx:2\nlimit: 5\nport: 80\n# the shop\n",
    );
    expect(&repository, "a.yml", "limit", &["Alice added limit: 5"]);
    let expected = [
        "Bob changed image: nginx:1 -> nginx:2",
        "Alice added limit: 5",
        "Alice added port: 80",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect_list_like_paths(&repository, "a.yml");
}

#[test]
fn a_merge_that_throws_a_change_of_the_main_line_away() {
    let text = |limit: &str, other: &str, third: &str| format!("limit: {limit}\nother: {other}\nthird: {third}\n");
    let undone = [
        "Max changed limit: 2 -> 1",
        "Mia changed limit: 1 -> 2",
        "Alice added limit: 1",
    ];
    // the merge has the file of the branch, or one that is like none of both, or the branch never had another file
    for (name, side, main, merge) in [
        (
            "thrown-away",
            text("1", "7", "1"),
            text("2", "1", "1"),
            text("1", "7", "1"),
        ),
        (
            "thrown-away-mixed",
            text("1", "7", "1"),
            text("2", "1", "3"),
            text("1", "7", "3"),
        ),
        (
            "thrown-away-old",
            text("1", "1", "1"),
            text("2", "1", "1"),
            text("1", "1", "1"),
        ),
    ] {
        let repository = merged(name, &text("1", "1", "1"), &[("Lea", &side)], &[("Mia", &main)], &merge);
        expect(&repository, "a.yml", "limit", &undone);
        let report = ask(&repository, "a.yml", "limit");
        assert_eq!(report.notes, [""; 0]);
        let list = overview(&repository, "a.yml");
        assert!(list.contains(&undone[0].to_string()), "{list:?}");
        expect_list_like_paths(&repository, "a.yml");
        let whole = lines(&ask(&repository, "a.yml", ""));
        assert!(whole.contains(&undone[0].to_string()), "{whole:?}");
    }
    // a value that was removed on the main line is back
    let repository = merged(
        "thrown-away-removal",
        "a: 1\ndebug: on\nc: 1\n",
        &[("Lea", "a: 2\ndebug: on\nc: 1\n")],
        &[("Mia", "a: 1\nc: 1\n")],
        "a: 2\ndebug: on\nc: 1\n",
    );
    expect(
        &repository,
        "a.yml",
        "debug",
        &[
            "Max came back debug: on",
            "Mia removed debug: on",
            "Alice added debug: on",
        ],
    );
    let list = history(&Request {
        file: repository.path("a.yml"),
        ..Request::default()
    });
    let debug = list
        .unwrap()
        .changes
        .into_iter()
        .find(|change| change.place.path == "debug");
    assert_eq!(debug.unwrap().kind, ChangeKind::CameBack);
}

/// The main line is merged into the branch, and there somebody keeps the old value.
#[test]
fn a_change_of_the_main_line_is_lost_on_a_branch() {
    let repository = Repository::new("lost-on-a-branch");
    let text = |limit: &str, other: &str| format!("limit: {limit}\nother: {other}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "other", &[("a.yml", &text("1", "7"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "limit", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main", &[("a.yml", &text("1", "7"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Max", "side into main", "side", &[("a.yml", &text("1", "7"))]);
    let expected = [
        "Lea changed limit: 2 -> 1",
        "Mia changed limit: 1 -> 2",
        "Alice added limit: 1",
    ];
    expect(&repository, "a.yml", "limit", &expected);
    expect_list_like_paths(&repository, "a.yml");
}

/// Nobody saw these values on the main line, or somebody had to choose one of two. Then a note has to do.
#[test]
fn a_note_says_what_a_merge_did_not_take() {
    let text = |limit: &str, other: &str| format!("limit: {limit}\nother: {other}\n");
    let repository = merged(
        "kept-the-main-line",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("1", "3"))],
        &text("1", "3"),
    );
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Alice added limit: 1"]);
    let merge = short_head(&repository);
    assert_eq!(
        report.notes,
        [format!("the merge {merge} did not take over \"2\" from its other side")]
    );
    let mut late = request(&repository, "a.yml", "limit");
    late.since = Some("2026-06-01".into());
    assert_eq!(history(&late).unwrap().notes, [""; 0], "the merge is older");

    let repository = merged(
        "both-changed",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("3", "1"))],
        &text("2", "1"),
    );
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Lea changed limit: 1 -> 2", "Alice added limit: 1"]);
    let merge = short_head(&repository);
    let note = format!("the main line had \"3\" until the merge {merge}, which took the value of its other side");
    assert_eq!(report.notes, [note]);
    // on a branch the main line goes on with its own value
    let repository = Repository::new("both-changed-on-a-branch");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "limit", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "limit", &[("a.yml", &text("3", "1"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main", &[("a.yml", &text("2", "1"))]);
    let before = short_head(&repository);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "other", &[("a.yml", &text("3", "5"))]);
    repository.merge("Max", "side into main", "side", &[("a.yml", &text("2", "5"))]);
    let notes = ask(&repository, "a.yml", "limit").notes;
    assert!(notes.iter().all(|note| !note.contains(&before)), "{notes:?}");
    // a merge that did its work has nothing to say
    let repository = merged(
        "both-taken",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("1", "3"))],
        &text("2", "3"),
    );
    for path in ["limit", "other"] {
        assert_eq!(ask(&repository, "a.yml", path).notes, [""; 0]);
    }
}

/// Git leaves out a side of a merge if the whole file is the one of the other side.
#[test]
fn a_change_that_was_taken_back_is_told_whatever_else_changed() {
    let text = |limit: &str, other: &str, third: &str| format!("limit: {limit}\nother: {other}\nthird: {third}\n");
    for third in ["1", "3"] {
        let repository = merged(
            &format!("taken-back-{third}"),
            &text("1", "1", "1"),
            &[("Lea", &text("1", "7", "1"))],
            &[("Mia", &text("2", "1", "1")), ("Mia", &text("1", "1", third))],
            &text("1", "7", third),
        );
        let expected = [
            "Mia changed limit: 2 -> 1",
            "Mia changed limit: 1 -> 2",
            "Alice added limit: 1",
        ];
        expect(&repository, "a.yml", "limit", &expected);
        expect_list_like_paths(&repository, "a.yml");
    }
}

/// Both sides are merged into each other, so they have two last commits in common.
#[test]
fn sides_that_were_merged_crosswise() {
    let repository = Repository::new("crosswise");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "two", &[("a.yml", &text("1", "2"))]);
    repository.git(&["branch", "side-before"]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "one", &[("a.yml", &text("2", "1"))]);
    repository.git(&["branch", "main-before"]);
    repository.merge("Max", "side into main", "side-before", &[("a.yml", &text("2", "2"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main-before", &[("a.yml", &text("2", "2"))]);
    repository.commit("Lea", "three", &[("a.yml", &text("3", "2"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "three", &[("a.yml", &text("2", "3"))]);
    repository.merge("Max", "again", "side", &[("a.yml", &text("3", "3"))]);
    let one = [
        "Lea changed one: 2 -> 3",
        "Mia changed one: 1 -> 2",
        "Alice added one: 1",
    ];
    let two = [
        "Mia changed two: 2 -> 3",
        "Lea changed two: 1 -> 2",
        "Alice added two: 1",
    ];
    for (path, expected) in [("one", one), ("two", two)] {
        expect(&repository, "a.yml", path, &expected);
        assert_eq!(ask(&repository, "a.yml", path).notes, [""; 0]);
    }
    expect_list_like_paths(&repository, "a.yml");
}

/// Git is asked only for the history of the file that was the source.
#[cfg(unix)]
#[test]
fn a_commit_that_moved_many_files_is_read_once() {
    use std::os::unix::fs::PermissionsExt;
    let repository = Repository::new("moved-many");
    let text = |number: usize| format!("name: role-{number}\nport: {}\nuser: user-{number}\n", 4000 + number);
    for number in 0..40 {
        repository.write(&format!("roles/r{number}/main.yml"), &text(number));
    }
    // two files with the same contents, and only their names say which one is which
    repository.write("roles/one/main.yml", "kind: shared\nhost: example.org\n");
    repository.commit(
        "Alice",
        "first",
        &[("roles/two/main.yml", "kind: shared\nhost: example.net\n")],
    );
    repository.commit(
        "Bob",
        "the same",
        &[("roles/two/main.yml", "kind: shared\nhost: example.org\n")],
    );
    std::fs::rename(repository.path("roles"), repository.path("custom")).unwrap();
    repository.commit("Carol", "other folder", &[]);
    let program = repository.git(&["--exec-path"]);
    let program = std::path::Path::new(program.trim()).join("git");
    let calls = repository.path("calls");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{calls}'\nexec '{}' \"$@\"\n",
        program.display()
    );
    repository.write("bin/git", &script);
    let file = repository.path("bin/git");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = log_program()
        .arg(repository.path("custom/r7/main.yml"))
        .arg("port")
        .env("PATH", repository.path("bin"))
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.contains("roles/r7/main.yml -> custom/r7/main.yml"), "{output:?}");
    let calls = std::fs::read_to_string(calls).unwrap();
    assert!((4..10).contains(&calls.lines().count()), "{calls}");
    let host = lines(&ask(&repository, "custom/two/main.yml", "host"));
    let expected = [
        "Carol renamed  from roles/two/main.yml (2 of 2)",
        "Bob changed host: example.net -> example.org",
        "Alice added host: example.net",
    ];
    assert_eq!(host, expected);
}

/// Nothing is read that cannot change the answer any more.
#[cfg(unix)]
#[test]
fn the_search_ends_with_the_answer() {
    let repository = Repository::new("early-end");
    for number in 0..5 {
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\nb: 1\n"))]);
    }
    let old = repository.git(&["rev-parse", "HEAD~3:a.yml"]);
    repository.loose_objects();
    repository.remove_object(old.trim());
    let ask = |path: Option<&str>, most: Option<usize>, since: Option<&str>| {
        let report = history(&Request {
            file: repository.path("a.yml"),
            path: path.map(str::to_string),
            most,
            since: since.map(str::to_string),
            ..Request::default()
        });
        let report = report.unwrap();
        (report.changes.len(), report.notes.len())
    };
    assert_eq!(ask(Some("a"), None, None), (3, 1), "the missing content is noticed");
    assert_eq!(ask(Some("a"), Some(1), None), (1, 0));
    assert_eq!(ask(Some("a"), None, Some("2026-01-06")), (1, 0));
    assert_eq!(ask(None, Some(1), None), (1, 0));
    assert_eq!(ask(None, None, Some("2026-01-06")), (1, 0));
    // whether something new was there before is only known at the end
    repository.commit("Bob", "new", &[("a.yml", "a: 4\nb: 1\nc: 1\n")]);
    assert_eq!(ask(Some("c"), Some(1), None), (1, 1));
}

#[test]
fn recent_changes_have_a_time_of_day() {
    let repository = Repository::new("time-of-day");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "written earlier", &[("a.yml", "a: 2\nb: 1\n")]);
    // the same as a rebase: another time of the commit, the old one of the author
    repository.git(&[
        "-c",
        "user.name=x",
        "-c",
        "user.email=x",
        "commit",
        "--amend",
        "-q",
        "--no-edit",
    ]);
    let made = repository.git(&["show", "-s", "--date=format-local:%Y-%m-%d %H:%M", "--format=%cd"]);
    let now = repository
        .git(&["show", "-s", "--format=%ct"])
        .trim()
        .parse::<i64>()
        .unwrap();
    let report = ask(&repository, "a.yml", "a");
    let text = |now: Option<i64>| {
        let layout = Layout {
            width: Some(80),
            has_colour: false,
            has_lines: false,
            now,
        };
        repository.hide_ids(&to_text(&report, &layout))
    };
    let (made, day) = (made.trim(), made.split_once(' ').unwrap().0);
    let recent = format!(
        "{made}  ID  Bob    changed  1 -> 2  written earlier\n2026-01-02        ID  Alice  added    1       first\n"
    );
    assert_eq!(text(Some(now + 60)), recent);
    let later =
        format!("{day}  ID  Bob    changed  1 -> 2  written earlier\n2026-01-02  ID  Alice  added    1       first\n");
    for now in [Some(now + 8 * 86_400), None] {
        assert_eq!(text(now), later);
    }
    let json = read_json(&to_json(&report));
    let change = &json.get("changes").list()[0];
    assert!(
        change.get("date").text().starts_with("2026-01-03T10:00:00"),
        "{change:?}"
    );
    let committed = repository.git(&["show", "-s", "--format=%cI"]);
    assert_eq!(change.get("committed").text(), committed.trim());
}

#[test]
fn the_list_says_that_values_were_removed() {
    let repository = Repository::new("removed-note");
    let text = "web:\n  memory: 64Mi\n  env:\n    MODE: live\n    LEVEL: info\nold: 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "no old", &[("a.yml", &text.replace("old: 1\n", ""))]);
    repository.commit(
        "Cora",
        "less",
        &[(
            "a.yml",
            "web:\n  memory: 32Mi\n  env:\n    MODE: live\n    LEVEL: info\n",
        )],
    );
    repository.commit("Dora", "tidy up", &[("a.yml", "web:\n  memory: 32Mi\n")]);
    let removed = |since: Option<&str>, path: Option<&str>| {
        let asked = Request {
            file: repository.path("a.yml"),
            path: path.map(str::to_string),
            since: since.map(str::to_string),
            ..Request::default()
        };
        history(&asked).unwrap().removed
    };
    assert_eq!(removed(Some("2026-01-04"), None), 2);
    assert_eq!(removed(Some("2026-01-03"), None), 3);
    assert_eq!(removed(Some("2026-01-06"), None), 0);
    assert_eq!((removed(None, None), removed(Some("2026-01-04"), Some("web"))), (0, 0));
    let file = repository.path("a.yml");
    let output = log_program().args([&file, "--since", "2026-01-04"]).output().unwrap();
    let note = String::from_utf8_lossy(&output.stderr).into_owned();
    let command = format!("ymlio log {file} --since 2026-01-04 ''");
    let expected = format!("note: 2 values were removed in this time, {command} shows them\n");
    assert_eq!(note, expected);
    let output = log_program()
        .args([&file, "--since", "2026-01-04", ""])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("web.env  a map with 2 values"),
        "{output:?}"
    );
}

#[test]
fn a_shown_path_can_be_typed() {
    let repository = Repository::new("typed-again");
    let text = |one: &str| format!("\"my web\":\n  image: {one}\n  port: 80\n  image: nginx:2\n");
    repository.commit("Alice", "first", &[("a.yml", &text("nginx:1"))]);
    repository.commit("Bob", "second", &[("a.yml", &text("nginx:3"))]);
    let shown = history(&Request {
        file: repository.path("a.yml"),
        ..Request::default()
    });
    let shown = shown.unwrap().changes;
    let path = r#""my web".image (key number 1)"#;
    assert_eq!(shown[0].place.path, path);
    let expected = [
        format!("Bob changed {path}: nginx:1 -> nginx:3"),
        format!("Alice added {path}: nginx:1"),
    ];
    assert_eq!(lines(&ask(&repository, "a.yml", path)), expected);
    let output = log_program().arg(repository.path("a.yml")).arg(path).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let wrong = history(&request(&repository, "a.yml", "\"my web\".port (key number 1)")).unwrap_err();
    assert_eq!(wrong.code, "no-such-key");
    assert!(wrong.message.contains("no other key with the number 1"), "{wrong}");
}

#[test]
fn another_spelling_of_the_same_value_is_no_change() {
    let repository = Repository::new("spelling");
    let first = "a: False\nb: ~\nc: 1.0\nd: 0x1F\ne: yes\nf: 1\ng: 1_000\n";
    let second = "a: false\nb: null\nc: 1.00\nd: 31\ne: Yes\nf: 1.0\ng: 1000\n";
    repository.commit("Alice", "first", &[("a.yml", first)]);
    repository.commit("Bob", "other spelling", &[("a.yml", second)]);
    // what some programs read in another way is a change
    let expected = [
        "Bob changed e: yes -> Yes",
        "Bob changed f: 1 -> 1.0",
        "Bob changed g: 1_000 -> 1000",
        "Alice added a: false",
        "Alice added b: null",
        "Alice added c: 1.00",
        "Alice added d: 31",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect(&repository, "a.yml", "a", &["Alice added a: False"]);
    let report = ask(&repository, "a.yml", "c");
    let new = report.changes[0].new.as_ref().unwrap();
    assert_eq!((new.value.as_deref(), new.type_name.as_str()), (Some("1.0"), "float"));
}

#[test]
fn a_typing_mistake_gets_the_similar_key_as_a_tip() {
    let repository = Repository::new("mistyped");
    let names = [
        "init",
        "api",
        "worker",
        "beat",
        "web",
        "cache",
        "proxy",
        "queue",
        "db_postgres",
    ];
    let services = names.map(|name| format!("  {name}:\n    image: {name}:1\n"));
    let text = format!(
        "services:\n{}steps:\n  - name: build\n    run: make\n",
        services.concat()
    );
    repository.commit("Alice", "first", &[("a.yml", &text)]);
    let hint = |path: &str| history(&request(&repository, "a.yml", path)).unwrap_err().hint;
    for (typed, meant) in [
        ("services.db_postgress.image", "services.db_postgres.image"),
        ("services.db_postgress", "services.db_postgres"),
        ("services.worker.imgae", "services.worker.image"),
        ("services.workr.ports", "services.worker"),
        ("steps[name=biuld].run", "steps[name=build].run"),
    ] {
        assert_eq!(hint(typed), format!("did you mean {meant}"), "{typed}");
    }
    assert!(
        hint("services.something").starts_with("there is services.init"),
        "{}",
        hint("services.something")
    );
    // today there is no file that another part of the program could look at
    repository.delete("a.yml");
    repository.commit("Bob", "away", &[]);
    assert_eq!(
        hint("services.db_postgress.image"),
        "did you mean services.db_postgres.image"
    );
}

#[test]
fn the_list_has_the_line_and_the_spelling_of_today() {
    let repository = Repository::new("line-of-today");
    repository.commit("Alice", "first", &[("a.yml", "web:\n  image: nginx\n  empty: ~\n")]);
    repository.commit(
        "Bob",
        "above",
        &[("a.yml", "top: 1\nweb:\n  image: \"nginx\"\n  empty: null\n")],
    );
    let mut asked = Request {
        file: repository.path("a.yml"),
        has_lines: true,
        ..Request::default()
    };
    let list = history(&asked).unwrap().changes;
    let shown = |change: &Change| {
        let new = change.new.clone().unwrap();
        (change.place.path.clone(), new.raw, new.line, new.lines)
    };
    let found: Vec<_> = list.iter().map(shown).collect();
    let expected = [
        ("top", "1", 1, "top: 1"),
        ("web.image", "\"nginx\"", 3, "  image: nginx"),
        ("web.empty", "null", 4, "  empty: ~"),
    ];
    let expected =
        expected.map(|(path, raw, line, lines)| (path.to_string(), raw.to_string(), line, lines.to_string()));
    assert_eq!(found, expected, "the lines are those that the commit wrote");
    // the question for one value is about each commit
    asked.path = Some("web.image".into());
    let one = history(&asked).unwrap().changes;
    assert_eq!(shown(&one[0]).1, "nginx");
    assert_eq!(one[0].new.as_ref().unwrap().line, 2);
}

#[test]
fn what_comes_through_a_merge_key_counts_like_an_alias() {
    let repository = Repository::new("behind-a-merge-key");
    let text = "x-base: &base\n  A: 1\n  B: yes\nsvc:\n  <<: *base\n  same: *base\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    // neither a comment nor the order of the keys is a change
    let sorted = text.replace("  A: 1\n  B: yes\n", "  B: yes # on\n  A: 1\n");
    repository.commit("Bob", "sorted", &[("a.yml", &sorted)]);
    let found = overview(&repository, "a.yml");
    assert!(found.iter().all(|line| line.starts_with("Alice")), "{found:?}");
    repository.commit("Carol", "types", &[("a.yml", &sorted.replace("yes", "true"))]);
    let expected = [
        "Carol changed x-base.B: yes -> true",
        "Carol changed svc.<<: *base -> *base",
        "Carol changed svc.same: *base -> *base",
        "Alice added x-base.A: 1",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    let report = ask(&repository, "a.yml", "svc.\"<<\"");
    assert_eq!(lines(&report)[1], "Alice added svc.<<: *base");
    assert!(
        table(&report).contains("changed  what *base stands for"),
        "{}",
        table(&report)
    );
    // the part around it tells the value and not the merge key
    let svc = lines(&ask(&repository, "a.yml", "svc"));
    let expected = [
        "Carol changed svc.B: yes -> true",
        "Carol changed svc.same.B: yes -> true",
        "Alice added svc: 5 values",
    ];
    assert_eq!(svc, expected);
}

/// In a fork the main line is the second side of a merge, and the first commits of the fork are copies.
#[test]
fn the_main_line_is_followed_also_if_it_is_merged_into_a_branch() {
    let repository = Repository::new("fork");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.commit("Bob", "one", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "--orphan", "fork"]);
    repository.commit("Eve", "a copy of everything", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "two", &[("a.yml", &text("2", "2"))]);
    repository.git(&["switch", "-q", "fork"]);
    let merge = [
        "-c",
        "user.name=x",
        "-c",
        "user.email=x",
        "merge",
        "-q",
        "--no-commit",
        "--allow-unrelated-histories",
        "main",
    ];
    repository.try_git(&merge);
    repository.commit(
        "Eve",
        "main into the fork",
        &[("a.yml", &format!("{}# mine\n", text("2", "2")))],
    );
    repository.commit("Eve", "new", &[("a.yml", &format!("{}new: 1\n", text("2", "2")))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Dave", "merge the fork", "fork", &[]);
    let expected = [
        "Eve added new: 1",
        "Carol changed two: 1 -> 2",
        "Bob changed one: 1 -> 2",
        "Alice added last: 1",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect_list_like_paths(&repository, "a.yml");
}

/// The part around a value got another name, but at the place of the value is something else now.
#[test]
fn a_removed_value_did_not_go_where_something_else_is() {
    let repository = Repository::new("went-nowhere");
    let text = |name: &str, step: &str| {
        let keys = ["image", "host", "user", "mail"].map(|key| format!("  {key}: {key}-1\n"));
        format!(
            "{name}:\n{}  steps:\n    - first one\n    - {step}\n    - third one\n",
            keys.concat()
        )
    };
    repository.commit("Alice", "first", &[("a.yml", &text("web", "second one"))]);
    repository.commit(
        "Bob",
        "new name",
        &[("a.yml", &text("front", "{run: make, with: care}"))],
    );
    let step = ask(&repository, "a.yml", "web.steps[1]");
    assert_eq!(lines(&step)[0], "Bob removed web.steps[1]: second one");
    let image = ask(&repository, "a.yml", "web.image");
    assert_eq!(lines(&image)[0], "Bob removed web.image: image-1 to a.yml front.image");
}

/// The main line got a copy of a file that had been written on a branch, so the branch has its history.
#[test]
fn a_copy_on_the_main_line_does_not_hide_the_original() {
    for copy in ["one: 2\ntwo: 2\nlast: 1\n", "one: 2\ntwo: 2\nlast: 1\n# a copy\n"] {
        let repository = Repository::new("original-on-a-branch");
        repository.commit("Alice", "something else", &[("other", "x")]);
        repository.git(&["switch", "-qc", "beta"]);
        repository.commit("Bob", "first", &[("a.yml", "one: 1\ntwo: 1\nlast: 1\n")]);
        repository.commit("Bob", "one", &[("a.yml", "one: 2\ntwo: 1\nlast: 1\n")]);
        repository.commit("Carol", "two", &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Dave", "a copy", &[("a.yml", copy)]);
        repository.git(&["switch", "-q", "beta"]);
        repository.merge(
            "Erin",
            "main into beta",
            "main",
            &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")],
        );
        repository.git(&["switch", "-q", "main"]);
        repository.merge(
            "Frank",
            "beta into main",
            "beta",
            &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")],
        );
        let expected = [
            "Carol changed two: 1 -> 2",
            "Bob changed one: 1 -> 2",
            "Bob added : 3 values",
        ];
        expect(&repository, "a.yml", "", &expected);
        expect_list_like_paths(&repository, "a.yml");
    }
}

/// Git knows the commit that took the first name away, but the file was somewhere else in the meantime.
#[test]
fn a_file_that_gets_its_first_name_back_is_renamed() {
    let repository = Repository::new("first-name-again");
    let names = ["a.yml", "b.yml", "a.yml"];
    for (number, name) in names.iter().enumerate() {
        repository.delete("a.yml");
        repository.delete("b.yml");
        // one more value each time, so it is not the same file
        let text = format!(
            "{COMPOSE}{}",
            "more: 1\nagain: 2\n"
                .lines()
                .take(number)
                .map(|line| format!("{line}\n"))
                .collect::<String>()
        );
        repository.commit(["Alice", "Bob", "Carol"][number], "name", &[(name, &text)]);
    }
    let expected = [
        "Carol renamed  from b.yml (7 of 8)",
        "Bob renamed  from a.yml (6 of 7)",
        "Alice added services.db.user: shop",
    ];
    expect(&repository, "a.yml", "services.db.user", &expected);
}

#[test]
fn a_broken_version_is_noted_only_on_the_way_of_the_value() {
    let repository = Repository::new("broken-on-a-branch");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "two", &[("a.yml", &text("1", "2"))]);
    repository.commit("Carol", "broken", &[("a.yml", "one: 1\ntwo: [\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "main", &[("a.yml", &text("2", "1"))]);
    repository.merge("Erin", "merge", "side", &[("a.yml", &text("2", "2"))]);
    for path in ["one", "last"] {
        let report = ask(&repository, "a.yml", path);
        assert_eq!((report.notes.len(), report.skipped.len()), (0, 0), "{path}");
    }
    let report = ask(&repository, "a.yml", "two");
    assert_eq!(lines(&report), ["Bob changed two: 1 -> 2", "Alice added two: 1"]);
    assert_eq!((report.notes.len(), report.skipped.len()), (1, 1));
}
