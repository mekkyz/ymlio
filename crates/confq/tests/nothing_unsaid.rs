//! What goes without being asked for has to be named in a note.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

#[test]
fn a_comment_further_to_the_right_below_a_deleted_entry_is_named() {
    let text = "s:\n  w:\n    image: a\n    restart: b\n      # keep this\n      # and this\n    ports: [80]\n";
    let place = Workplace::new(&[("f.yml", text)]);
    let note = "note: f.yml: line 5: the comment below s.w.restart goes with it: # keep this and 1 more line\n";
    for path in ["s.w.restart", "s[*].restart"] {
        place.write("f.yml", text);
        place.run(&["delete", "f.yml", path]).expect(0, "", &[note]);
        assert_eq!(place.read("f.yml"), "s:\n  w:\n    image: a\n    ports: [80]\n");
    }
    place.write("f.yml", text);
    let patch = place.run_with("[{op: remove, path: /s/w/restart}]", &["patch", "f.yml", "-"]);
    patch.expect(0, "", &[&note.replace("s.w.", "/s/w/")]);
    // the comment stays there if only the value changes
    place.write("f.yml", text);
    let set = place.run(&["set", "f.yml", "s.w.restart", "[c, d]", "--yaml"]);
    assert!(!set.messages.contains("note:"), "{}", set.messages);
    assert!(place.read("f.yml").contains("      # keep this\n      # and this\n"));
}

#[test]
fn a_note_says_that_an_action_replaces_a_whole_map() {
    let text = "a: {b: hunter2}\nl: [1, 2]\ne: {}\nx: 1\n";
    let map = "line 1: this was a map with 1 key, all of it is replaced\n";
    let list = "line 2: this was a list with 2 items, all of it is replaced\n";
    let place = Workplace::new(&[("g.yml", text)]);
    for (path, value, expected) in [
        ("a", "{{ x }}", vec![map]),
        ("a", "{{ .Values.x }}", vec![map]),
        ("a", "null", vec![map]),
        ("[*]", "{{ x }}", vec![map, list]),
        ("a", "{c: 1}", vec![]),
        ("e", "{{ x }}", vec![]),
        ("x", "{{ x }}", vec![]),
    ] {
        place.write("g.yml", text);
        let ran = place.run(&["set", "g.yml", path, value]);
        ran.says(0, &expected);
        assert_eq!(
            ran.messages.matches("this was a").count(),
            expected.len(),
            "{}",
            ran.messages
        );
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    place.write("g.yml", text);
    place
        .run(&["set", "g.yml", "a", "hello"])
        .says(2, &["would replace all of it"]);
}

#[test]
fn a_note_says_that_a_new_merge_key_would_be_a_normal_key() {
    let text = "l: &l {k: 1}\nc: {a: 1}\nd: {<<: *l}\n";
    let place = Workplace::new(&[("h.yml", text)]);
    let note = "the new key \"<<\" has quotes, so it takes in nothing, 'confq edit' can write << without them\n";
    for (path, lines, after) in [
        ("c.<<", "line 2", text.replace("{a: 1}", "{a: 1, \"<<\": *l}")),
        (
            "c.n.<<",
            "line 2",
            text.replace("{a: 1}", "{a: 1, \"n\": {\"<<\": *l}}"),
        ),
        (
            "[*].<<",
            "lines 1, 2",
            text.replace("k: 1}", "k: 1, \"<<\": *l}")
                .replace("{a: 1}", "{a: 1, \"<<\": *l}"),
        ),
    ] {
        place.write("h.yml", text);
        let set = place.run(&["set", "h.yml", path, "*l", "--yaml", "--create"]);
        set.expect(0, "", &[&format!("note: h.yml: {lines}: {note}")]);
        assert_eq!(place.read("h.yml"), after);
    }
    place.write("h.yml", text);
    let patch = place.run_with("[{op: add, path: /c/<<, value: {q: 1}}]", &["patch", "h.yml", "-"]);
    patch.expect(0, "", &[&format!("note: h.yml: line 2: {note}")]);
    // a merge key gets quotes at its new place
    for name in ["copy", "move"] {
        place.write("h.yml", text);
        let operation = format!("[{{op: {name}, from: /d/<<, path: /c/<<}}]");
        let patch = place.run_with(&operation, &["patch", "h.yml", "-"]);
        patch.expect(0, "", &[&format!("note: h.yml: line 2: {note}")]);
        assert!(place.read("h.yml").contains("\"<<\": "), "{}", place.read("h.yml"));
    }
    place.write("h.yml", text);
    // this one is a merge key and stays one
    let set = place.run(&["set", "h.yml", "d.<<", "[*l]", "--yaml"]);
    assert!(set.code == 0 && !set.messages.contains("quotes"), "{}", set.messages);
}

#[test]
fn a_note_names_the_comments_that_go_with_an_old_value() {
    let text = "a:\n  b: 1 # one\n  # two\n  c: 2\nl:\n  - 1 # same\nn: 1 # stays\n";
    let place = Workplace::new(&[("f.yml", text)]);
    let of_map = "line 2: this comment goes with the old value: # one and 1 more line\n";
    for (path, value, expected) in [
        ("a", "{z: 1}", Some(of_map)),
        ("l", "- 1 # same\n- 2\n", None),
        ("n", "2", None),
        ("n", "2 # new", None),
    ] {
        place.write("f.yml", text);
        let ran = place.run(&["set", "f.yml", path, value, "--yaml"]);
        ran.says(0, expected.as_slice());
        let count = ran.messages.matches("goes with the old value").count();
        assert_eq!(count, expected.iter().count(), "{}", ran.messages);
    }
    place.write("f.yml", text);
    let patch = place.run_with("[{op: replace, path: /a, value: 1}]", &["patch", "f.yml", "-"]);
    patch.expect(0, "", &[of_map]);
}

#[test]
fn a_comment_that_sounds_like_another_note_is_named_too() {
    let text = "x:\n  a: 1\n  b: 2\n  # c is a new key\n\n  c: 3\n";
    let place = Workplace::new(&[("f.yml", text)]);
    let note = "note: f.yml: line 4: the comment below x.b goes with it: # c is a new key\n";
    place.run(&["delete", "f.yml", "[*].b"]).says(0, &[note]);
    let set = place.run(&["set", "f.yml", "[*].d", "1"]);
    assert!(set.code == 0 && !set.messages.contains("note:"), "{}", set.messages);
}

#[test]
fn a_patch_names_the_quoted_merge_keys_that_are_left() {
    let text = "l: &l {k: 1}\nc: {a: 1}\nd: {<<: *l}\no:\n  - {\"<<\": 1}\n  - 2\n";
    let place = Workplace::new(&[("h.yml", text), ("j.json", "{\"c\": {\"a\": 1}}\n")]);
    for (patch, expected) in [
        ("[{op: add, path: /c/<<, value: 1}]", Some("line 2: ")),
        ("[{op: add, path: /c/n, value: {<<: {q: 1}}}]", Some("line 2: ")),
        ("[{op: replace, path: /c, value: {<<: {q: 1}}}]", Some("line 2: ")),
        ("[{op: add, path: /o/-, value: {<<: 1}}]", Some("line ")),
        (
            "[{op: add, path: /o/0, value: 0}, {op: add, path: /c/<<, value: 1}]",
            Some("line 2: "),
        ),
        ("[{op: add, path: /c/<<, value: 1}, {op: remove, path: /c/<<}]", None),
        (
            "[{op: add, path: /c/<<, value: 1}, {op: move, from: /c/<<, path: /c/z}]",
            None,
        ),
        (
            "[{op: replace, path: /c, value: {<<: 1}}, {op: replace, path: /c, value: 1}]",
            None,
        ),
        // these were there before
        ("[{op: add, path: /o/0, value: 0}, {op: remove, path: /l/k}]", None),
        ("[{op: replace, path: /o/0/<<, value: 2}]", None),
        ("[{op: move, from: /d, path: /c/z}]", None),
    ] {
        let ran = place.run_with(patch, &["patch", "h.yml", "-", "-n"]);
        ran.says(0, &[]);
        let found: Vec<&str> = ran
            .messages
            .lines()
            .filter(|line| line.contains("the new key"))
            .collect();
        assert_eq!(found.len(), expected.iter().count(), "{patch}: {}", ran.messages);
        if let Some(line) = expected {
            assert!(
                found.concat().starts_with(&format!("note: h.yml: {line}")),
                "{patch}: {found:?}"
            );
        }
    }
    let note = "note: j.json: line 1: the new key \"<<\" takes in nothing, because JSON has no merge keys\n";
    let patch = place.run_with("[{op: add, path: /c/<<, value: 1}]", &["patch", "j.json", "-", "-n"]);
    patch.says(0, &[note]);
    place.run(&["set", "j.json", "c.<<", "1", "-n"]).says(0, &[note]);
}

#[test]
fn no_message_shows_a_value_of_a_broken_file() {
    let place = Workplace::new(&[]);
    for wrong in [
        "b: \"hunter2",
        "b: 'hunter2' hunter2",
        "b: @hunter2",
        "b: x: hunter2",
        "b: *hunter2",
        "b: [hunter2, hunter2",
        "b:hunter2",
        "b=hunter2",
        "b hunter2",
        "hunter2",
        "  k: hunter2",
        "b: |\n    KEY=hunter2\n   KEY=hunter2",
        "# hunter2\nb: %hunter2 # hunter2",
        "b: \"hunter2\\d\"",
        "<<<<<<< HEAD\nb: hunter2\n=======\nb: hunter2\n>>>>>>> x",
    ] {
        for (name, text) in [
            ("a.yml", format!("a: 1\n{wrong}\nc: 1\n")),
            ("compose.yml", format!("services:\n  w:\n    image: x\n{wrong}\n")),
            ("a.json", format!("{{\n  \"a\": 1,\n  {wrong}\n}}\n")),
        ] {
            for command in [
                &["lint", name][..],
                &["lint", name, "--format", "json"],
                &["lint", name, "--format", "github"],
                &["lint", name, "--format", "gitlab"],
                &["lint", name, "--format", "sarif"],
                &["lint", name, "--repair"],
                &["validate", name],
                &["set", name, "a", "2"],
                &["set", name, "a", "2", "--format", "json"],
                &["delete", name, "a"],
                &["rename", name, "a", "d"],
                &["move", name, "a", "d"],
                &["sort", name, "a"],
                &["get", name, "a"],
                &["paths", name, "--format", "json"],
                &["why", name, "a"],
                &["split", name],
                &["check", name],
            ] {
                place.write(name, &text);
                let ran = place.run(command);
                // a bare word in { } is a key, and files are called like keys
                if name == "a.json" && matches!(command[0], "split" | "check") {
                    continue;
                }
                // a file that can be read is shown if somebody asks for it
                let is_asked = command[0] == "check" || ran.code == 0 && matches!(command[0], "get" | "paths" | "why");
                let said = if is_asked {
                    ran.messages
                } else {
                    ran.output + &ran.messages
                };
                assert!(!said.contains("hunt"), "{command:?} {text}\n{said}");
            }
        }
    }
}

#[test]
fn a_note_names_the_places_that_still_have_a_deleted_name() {
    const TEXT: &str = "\
services:
  web:
    image: db
    depends_on: [db, cache]
  job:
    depends_on: {db: {condition: service_healthy}}
  db:
    image: postgres
    environment: {db: 1}
  cache:
volumes: {db: }
";
    let place = Workplace::new(&[("c.yml", TEXT)]);
    let note = "note: c.yml: db is gone, but it is still named at services.web.depends_on[0], services.job.depends_on.db, nothing changes there\n";
    place.run(&["delete", "c.yml", "services.db"]).says(0, &[note]);
    for (paths, expected) in [
        (vec!["services.cache"], 1),
        (vec!["services.cache", "services.web.depends_on[1]"], 0),
        // nobody uses the name of a single value
        (vec!["services.db.image"], 0),
        (vec!["services.db.environment"], 0),
        (vec!["services.web.depends_on"], 0),
    ] {
        place.write("c.yml", TEXT);
        let ran = place.run(&[&["delete", "c.yml"], paths.as_slice()].concat());
        assert_eq!(ran.code, 0);
        assert_eq!(
            ran.messages.matches("is still named at").count(),
            expected,
            "{paths:?} {}",
            ran.messages
        );
    }
    place.write("c.yml", TEXT);
    let ran = place.run(&["delete", "c.yml", "services.db", "--format", "json"]);
    ran.says(0, &["db is gone, but it is still named at"]);
}

/// Whoever reads that `db` is still named at `password` knows the password.
#[test]
fn no_note_about_a_deleted_name_tells_what_a_value_is() {
    const TEXT: &str = "\
services:
  shop:
    image: x
    user: shop
    command: [shop]
    environment: {PASSWORD: shop, needs: [shop]}
  web:
    volumes: [shop, {type: volume, source: shop}, {target: shop}]
    networks: {shop: {aliases: [shop]}}
    depends_on: [shop]
    extends: {service: shop, file: shop}
networks: {shop: {}}
volumes: {shop: }
jobs:
  shop: {}
  one: {needs: shop}
  two: {needs: [{job: shop, ref: shop}]}
db: {password: shop, users: [{name: shop}], keys: {shop: shop}}
";
    let service = "services.web.depends_on[0], services.web.extends.service, jobs.one.needs and 1 more";
    for file in ["c.yml", "k/c.yml"] {
        let place = Workplace::new(&[(file, TEXT)]);
        for (path, expected) in [
            ("services.shop", service),
            (
                "volumes.shop",
                "services.web.volumes[0], services.web.volumes[1].source",
            ),
            ("networks.shop", "services.web.networks.shop"),
        ] {
            place.write(file, TEXT);
            let word = file.split('/').next().unwrap();
            let ran = place.run(&["delete", word, path]);
            ran.says(
                0,
                &[&format!(
                    "shop is gone, but it is still named at {expected}, nothing changes there\n"
                )],
            );
            for secret in [
                "password", "PASSWORD", "user", "command", "image", "keys", "ref", "target", "aliases",
            ] {
                assert!(!ran.messages.contains(secret), "{path} {}", ran.messages);
            }
        }
    }
}
