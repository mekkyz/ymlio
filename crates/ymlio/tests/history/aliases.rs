//! Values that come through an alias or a merge key.

use super::*;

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
fn a_merge_key_with_its_tag_is_the_same_key() {
    let repository = Repository::new("merge-tag");
    let text = "common: &common {restart: always}\napp: &app\n  <<: *common\n  user: shop\nweb:\n  <<: *app\n  image: shop:1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let tagged = text.replace("<<", "!!merge <<").replace("shop:1", "shop:2");
    repository.commit("Bob", "another program wrote it", &[("a.yml", &tagged)]);
    expect(&repository, "a.yml", "web.<<", &["Alice added web.<<: *app"]);
    let newest = overview(&repository, "a.yml");
    let newest: Vec<_> = newest.iter().filter(|line| line.starts_with("Bob")).collect();
    assert_eq!(newest, ["Bob changed web.image: shop:1 -> shop:2"]);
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
    for change in list(&repository, "b.yml").changes {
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
        let place = list(&repository, &format!("a.yml:{line}")).place;
        assert_eq!(place.path, expected, "{line}");
    }
    let layout = layout(None, true);
    let asked = Request {
        has_lines: true,
        ..request_for(&repository, "a.yml", None)
    };
    let text = to_text(&history(&asked).unwrap(), &layout);
    assert!(text.contains("a.yml:3\n    +web: *tag\n"), "{text}");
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
    let expected = ["Bob removed api.<<: [*base]", "Alice added api.<<: [*base]"];
    expect(&repository, "a.yml", "api.<<", &expected);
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
