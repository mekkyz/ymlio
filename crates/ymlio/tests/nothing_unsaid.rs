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
