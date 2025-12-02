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
                "ymlio patch can move it, with {op: move, from: /a/0, path: /b/0}",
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
