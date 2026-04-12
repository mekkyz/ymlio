//! Keys and parts that got another name or another place in the same file.

use super::*;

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
    let coloured = Layout {
        has_colour: true,
        ..layout(None, false)
    };
    let text = to_text(&report, &coloured);
    assert!(text.contains("  guess: 2 of 3 values match\n"), "{text:?}");
}

fn shared(image: &str) -> String {
    format!("  image: {image}\n  restart: always\n  user: shop\n  memory: 512m\n  network: inner\n")
}

#[test]
fn a_part_gets_a_new_name_and_its_old_name_gets_new_content() {
    for (name, file, start, web) in [
        ("extends", "a.yml", "base:\n", "web:\n  extends: base\n"),
        ("alias", "a.yml", "base: &base\n", "web:\n  <<: *base\n"),
        ("other-file", "b.yml", "base:\n", "web:\n  extends: {file: b.yml}\n"),
    ] {
        let repository = Repository::new(&format!("base-{name}"));
        let build = |folder: &str| format!("  build: {folder}\n");
        let old = |image: &str, folder: &str| format!("web:\n{}{}", shared(image), build(folder));
        repository.commit("Alice", "first", &[("a.yml", &old("shop:1", "./one"))]);
        repository.commit("Bob", "shop 2", &[("a.yml", &old("shop:2", "./one"))]);
        repository.commit("Carol", "other folder", &[("a.yml", &old("shop:2", "./two"))]);
        let (base, web) = (
            format!("{start}{}", shared("shop:2")),
            format!("{web}{}", build("./two")),
        );
        if file == "a.yml" {
            repository.commit("Dave", "a base", &[("a.yml", &(base + &web))]);
        } else {
            repository.commit("Dave", "a base", &[("a.yml", &web), (file, &base)]);
        }
        let moved = "Dave moved base from a.yml web (5 of 5)";
        let expected = [
            moved,
            "Bob changed web.image: shop:1 -> shop:2",
            "Alice added web.image: shop:1",
        ];
        expect(&repository, file, "base.image", &expected);
        if file == "a.yml" {
            let whole = table(&ask(&repository, file, ""));
            let line = whole.lines().find(|line| line.contains("moved")).unwrap();
            let words: Vec<_> = line.split_whitespace().collect();
            assert_eq!(words, ["moved", "base", "from", "web"]);
        }
        // what stayed below the old name has nothing to do with the new one
        let part = [moved, expected[1], "Alice added web: 6 values"];
        expect(&repository, file, "base", &part);
        let newest = overview(&repository, file);
        assert!(
            !newest.iter().any(|line| line.starts_with("Dave added base")),
            "{newest:?}"
        );
        if name != "alias" {
            let old = lines(&ask(&repository, "a.yml", "web.restart"));
            assert_eq!(
                old[0],
                format!("Dave removed web.restart: always to {file} base.restart")
            );
        }
        let expected = [
            "Carol changed web.build: ./one -> ./two",
            "Alice added web.build: ./one",
        ];
        expect(&repository, "a.yml", "web.build", &expected);
    }
}

#[test]
fn a_new_part_like_one_that_only_changed_is_new() {
    let repository = Repository::new("like-another");
    repository.commit("Alice", "first", &[("a.yml", &format!("web:\n{}", shared("shop:1")))]);
    let both = format!("web:\n{}api:\n{}", shared("shop:2"), shared("shop:1"));
    repository.commit("Bob", "api", &[("a.yml", &both)]);
    expect(&repository, "a.yml", "api", &["Bob added api: 5 values"]);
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

/// Parts such as permissions are alike in many places, so a few equal values say nothing.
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
