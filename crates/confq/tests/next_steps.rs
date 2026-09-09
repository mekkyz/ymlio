//! An error says what to do next.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

/// Runs each command, which has to fail with this message and this tip and change nothing.
#[cfg(test)]
fn check(place: &Workplace, rows: &[(&[&str], &str, &str)]) {
    let before = place.all();
    for (arguments, message, tip) in rows {
        let ran = place.run(arguments);
        assert_eq!(
            (ran.code, ran.output.as_str()),
            (2, ""),
            "{arguments:?}: {}",
            ran.messages
        );
        ran.says(2, &[message, &format!("\n\n  tip: {tip}\n")]);
    }
    assert_eq!(place.all(), before);
}

#[test]
fn a_wrong_patch_shows_how_it_is_written() {
    let place = Workplace::new(&[("a.yml", "s: secret\nl: [1]\n")]);
    let names = "the names are add, remove, replace, move, copy and test";
    for (operation, message, tip) in [
        (
            "secret",
            "an operation is a map and not a single value",
            "write it as {op: replace, path: /a/b, value: 1}",
        ),
        ("{path: /s}", "the operation has no op", names),
        ("{op: put, path: /s}", "there is no operation put", names),
        ("{op: 1}", "op has to be a text", "put it in quotes"),
        (
            "{op: add}",
            "the operation add has no path",
            "add one such as path: /a/b",
        ),
        (
            "{op: add, path: /s}",
            "the operation add has no value",
            "add one such as value: 1",
        ),
        (
            "{op: move, path: /s}",
            "the operation move has no from",
            "add the old place, such as from: /a/b",
        ),
        (
            "{op: add, path: /s/a, value: 1}",
            "there is nothing at /s/a: this is a single value",
            "replace this one with a map or a list first",
        ),
        (
            "{op: add, path: /l/a, value: 1}",
            "there is nothing at /l/a: an item of a list needs a number or -",
            "the first item is 0, and - adds one at the end",
        ),
    ] {
        let ran = place.run_with(&format!("- {operation}\n"), &["patch", "a.yml", "-"]);
        ran.expect(2, "", &[message, &format!("\n\n  tip: {tip}\n")]);
        assert!(!ran.messages.contains("secret"), "{}", ran.messages);
    }
}

#[test]
fn an_entry_that_stays_where_it_is_has_a_way_on() {
    let place = Workplace::new(&[
        (
            "a.yml",
            "m:\n  b: 1\n  a: 2\nl:\n  - {name: x, v: 2}\n  - {name: y, v: 1}\n",
        ),
        ("anchor.yml", "x: &x 1\nm:\n  a: *x\nn:\n  b: 1\n"),
        ("chart/templates/a.yml", "m:\n  b: {{ .Values.b }}-x\n  a: 1\n"),
    ]);
    let taken = "delete that one first, or choose another name";
    check(
        &place,
        &[
            (
                &["sort", "a.yml", "m", "--by", "b"],
                "m is a map, and only a list is sorted by a key of its items",
                "leave out --by, then its own keys are sorted",
            ),
            (
                &["sort", "a.yml", "l", "--by", "zz"],
                "an item has no zz",
                "all of them have name, v",
            ),
            (
                &["sort", "chart/templates/a.yml", "m"],
                "lines with {{ }} can depend on their place",
                "move the lines in an editor",
            ),
            (
                &["move", "a.yml", "l[0]", "m.c"],
                "l[0] is an item of a list, and only a key of a map can be moved",
                "confq patch can move it, with {op: move, from: /a/0, path: /b/0}",
            ),
            (&["move", "a.yml", "m", "l"], "l is there already, on line 4", taken),
            (
                &["rename", "a.yml", "m.a", "b"],
                "the key b is there already, on line 2",
                taken,
            ),
            (
                &["move", "anchor.yml", "x", "n.x"],
                "line 3 uses the anchor &x of line 1, which would come after it",
                "write the value in place of the alias first",
            ),
            (
                &["get", "anchor.yml", "x[*]"],
                "x is a single value, so it has no entries",
                "leave out the [*] behind it",
            ),
        ],
    );
}

#[test]
fn a_wrong_file_or_document_has_a_way_on() {
    let mut place = Workplace::new(&[
        ("a.yml", "a: 1\nb: 2\n"),
        ("parts/a.yml", "1\n"),
        ("none/empty/.keep", ""),
        ("two.yml", "a: 1\n---\nb: 1\n"),
        ("brackets.yml", "{a: 1}\n"),
        ("l.jsonl", "{\"a\": 1}\n{\"a\": 2}\n"),
    ]);
    std::fs::remove_file(place.path("none/empty/.keep")).unwrap();
    // the folder of the tests is in the repository of confq
    let around = place.path("").parent().unwrap().display().to_string();
    place.set("GIT_CEILING_DIRECTORIES", &around);
    check(
        &place,
        &[
            (
                &["combine", "none", "-o", "x.yml"],
                "there are no files to combine",
                "name the files or a folder that has some",
            ),
            (
                &["check", "a.yml", "parts/a.yml"],
                "parts/a.yml is a file and not the folder with the parts",
                "did you mean confq check a.yml parts",
            ),
            (
                &["combine", "two.yml", "--into", "a.yml"],
                "two.yml is a file and not the folder with the parts",
                "name the folder that confq split has made",
            ),
            (
                &["combine", "a.yml", "-o", "brackets.yml", "--extend"],
                "files can only be added to a map with one key on each line",
                "write the map without the brackets first",
            ),
            (
                &["split", "l.jsonl", "--json"],
                "only a single value can be taken apart",
                "write one of them to its own file with confq get FILE '' --document 1",
            ),
            (
                &["get", "two.yml:3", "--document", "1"],
                "two.yml:3 is not in document 1",
                "it is in document 2, check the line or leave out --document",
            ),
            (
                &["set", "two.yml:3", "2", "--where", "a=1"],
                "two.yml:3 is in a document without a=1",
                "check the line and the condition",
            ),
            (
                &["log", "a.yml", "a"],
                "the file is not in a git repository",
                "a history starts with 'git init' and a first commit",
            ),
        ],
    );
}
