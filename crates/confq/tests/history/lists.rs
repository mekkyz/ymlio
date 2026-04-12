//! Entries of lists, with and without a name.

use super::*;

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

/// So a path that is copied from the log works in get, set and delete.
#[test]
fn every_path_of_the_log_leads_to_its_value() {
    let repository = Repository::new("copied-paths");
    let text = "command: [run, -c=/etc/a.conf, --verbose, 'C:\\x=1', 80:80, A=1]\nenv:\n  - name: 'a]b=\"c\"'\n    value: x\n  \
                - id: 7\n    value: y\n\"a.b\": [HOST, PORT=80]\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let tree = confq_core::parse(text).valid().unwrap();
    let lines = overview(&repository, "a.yml");
    assert!(
        lines.contains(&"Alice added command[-c=]: -c=/etc/a.conf".to_string()),
        "{lines:?}"
    );
    assert!(lines.len() >= 10, "{lines:?}");
    for line in lines {
        let (path, value) = line.strip_prefix("Alice added ").unwrap().rsplit_once(": ").unwrap();
        let path = tree.locate(0, &path.parse().unwrap()).unwrap();
        let found = tree.find(0, &path).unwrap().value;
        assert_eq!(tree.raw(tree.node(found).span), value, "{line}");
    }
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
    // one more at the start, and the one after it changes at the same time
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

#[test]
fn a_merge_undoes_a_change_in_a_list_without_names() {
    let repository = Repository::new("undone-entry");
    repository.commit("Alice", "first", &[("a.yml", "caps: [NET_ADMIN, SYS_TIME]\n")]);
    repository.git(&["switch", "-qc", "side"]);
    let side = "caps: [NET_ADMIN, SYS_TIME, MKNOD]\n";
    repository.commit("Bob", "one more", &[("a.yml", side)]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "another one", &[("a.yml", "caps: [NET_ADMIN, KILL]\n")]);
    repository.merge("Erin", "merge", "side", &[("a.yml", side)]);
    let expected = [
        "Erin changed caps[1]: KILL -> SYS_TIME",
        "Carol changed caps[1]: SYS_TIME -> KILL",
        "Alice added caps[1]: SYS_TIME",
    ];
    expect(&repository, "a.yml", "caps[1]", &expected);
    let whole = lines(&ask(&repository, "a.yml", ""));
    assert!(
        expected[..2].iter().all(|line| whole.contains(&line.to_string())),
        "{whole:?}"
    );
    expect_list_like_paths(&repository, "a.yml");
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

#[test]
fn very_deep_lists_do_not_take_minutes() {
    let repository = Repository::new("deep");
    let text = |value: &str| format!("a: {}{value}{}\n", "[".repeat(8_000), "]".repeat(8_000));
    repository.commit("Alice", "first", &[("a.yml", &text("1"))]);
    repository.commit("Bob", "second", &[("a.yml", &text("2"))]);
    let start = std::time::Instant::now();
    assert_eq!(lines(&ask(&repository, "a.yml", "a")).len(), 2);
    assert!(start.elapsed().as_secs() < 20);
}
