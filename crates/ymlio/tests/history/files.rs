//! Files that were renamed, split, combined or copied.

use super::*;

pub(super) const WEB: &str = "image: nginx:1.28\nrestart: always\nports:\n  - 80:80\n";

const DB: &str = "image: postgres:16\nuser: shop\ncommand: postgres -c shared_buffers=1GB\n";

pub(super) fn split_repository(name: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("compose.yml", COMPOSE)]);
    repository.commit("Bob", "update", &[("compose.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository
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
    assert_eq!(
        overview(&repository, "services/web.yml"),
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
fn a_similar_file_does_not_hide_where_the_content_was() {
    let web = |image: &str, memory: &str| {
        format!(
            "services:\n  web:\n    image: {image}\n    restart: always\n    user: shop\n    memory: {memory}\n    \
             network: inner\n    port: 8080\n"
        )
    };
    let db = "  db:\n    image: postgres:16\n";
    for (name, rest) in [("all-of-it", ""), ("one-service", db)] {
        for memory in ["512m", "256m"] {
            let repository = Repository::new(&format!("similar-{name}-{memory}"));
            let old = web("shop:1", "512m") + rest;
            repository.commit(
                "Alice",
                "first",
                &[("compose.yml", &old), ("testing.yml", &web("shop:2", "512m"))],
            );
            repository.commit("Bob", "shop 2", &[("compose.yml", &(web("shop:2", "512m") + rest))]);
            let services = if rest.is_empty() {
                String::new()
            } else {
                format!("services:\n{rest}")
            };
            let files = [
                ("compose.yml", format!("include: [core.yml]\n{services}")),
                ("core.yml", web("shop:2", "512m")),
                ("testing.yml", web("shop:2", memory)),
            ];
            let files = files.each_ref().map(|(file, text)| (*file, text.as_str()));
            repository.commit("Carol", "split", &files);
            let part = if rest.is_empty() { "services" } else { "services.web" };
            expect(
                &repository,
                "core.yml",
                "services.web.image",
                &[
                    &format!("Carol moved {part} from compose.yml {part} (6 of 6)"),
                    "Bob changed services.web.image: shop:1 -> shop:2",
                    "Alice added services.web.image: shop:1",
                ],
            );
            // the old file says the same
            let old = lines(&ask(&repository, "compose.yml", "services.web.image"));
            assert_eq!(
                old[0],
                "Carol removed services.web.image: shop:2 to core.yml services.web.image"
            );
            assert_eq!(old[1], "Bob changed services.web.image: shop:1 -> shop:2");
        }
    }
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
    // one value does not prove a copy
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

/// Git is asked only for the history of the file that was the source.
#[cfg(unix)]
#[test]
fn a_commit_that_moved_many_files_is_read_once() {
    let repository = Repository::new("moved-many");
    let text = |number: usize| format!("name: role-{number}\nport: {}\nuser: user-{number}\n", 4000 + number);
    for number in 0..40 {
        repository.write(&format!("roles/r{number}/main.yml"), &text(number));
    }
    // two files with the same contents, only their names are different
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
    let script = format!("echo \"$*\" >> '{calls}'\nexec '{}' \"$@\"\n", program.display());
    write_program(&repository.path("bin/git"), &script);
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

/// The file was somewhere else in the meantime.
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
fn a_file_that_became_json_with_comments_keeps_its_history() {
    let repository = Repository::new("became-json");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "image: nginx:1.27\nrestart: always\nuser: shop\n")],
    );
    repository.delete("a.yml");
    let json = "{\n  // the web server\n  \"image\": \"nginx:1.27\", // old\n  \"restart\": \"always\",\n  \"user\": \"shop\"\n}\n";
    repository.commit("Bob", "json", &[("a.jsonc", json)]);
    repository.commit("Carol", "update", &[("a.jsonc", &json.replace("1.27", "1.28"))]);
    let expected = [
        "Carol changed image: \"nginx:1.27\" -> \"nginx:1.28\"",
        "Bob renamed  from a.yml (3 of 3)",
        "Alice added image: nginx:1.27",
    ];
    expect(&repository, "a.jsonc", "image", &expected);
}
