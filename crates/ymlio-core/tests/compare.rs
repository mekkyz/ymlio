//! The difference in meaning from outside.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use ymlio_core::compare::{Data, MOST_DIFFERENCES, Report, What, compare};
use ymlio_core::{Path, Problem, Step, parse};

fn read_both(old: &str, new: &str) -> Report {
    let (old, new) = (parse(old), parse(new));
    compare(&Data::read(&old).unwrap(), &Data::read(&new).unwrap())
}

fn lines(old: &str, new: &str) -> Vec<String> {
    read_both(old, new)
        .differences
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn refused(text: &str) -> Problem {
    Data::read(&parse(text)).unwrap_err()
}

#[test]
fn the_same_meaning_has_no_difference() {
    for (old, new) in [
        ("a: 1\nb: 2\n", "b: 2\na: 1\n"),
        ("a: 1\n", "# top\na: 1 # side\n"),
        ("a: {b: [1, 2]}\n", "a:\n  b:\n    - 1\n    - 2\n"),
        ("a: text\nb: 'x y'\n", "\"a\": \"text\"\nb: x y\n"),
        ("a: |\n  one\n  two\n", "a: \"one\\ntwo\\n\"\n"),
        ("a: 1\nb: |\n  x\n", "a: 1\r\nb: |\r\n  x\r\n"),
        ("a: 1\n", "\u{feff}a: 1\n"),
        ("a: ~\nb: null\nc:\n", "a:\nb: NULL\nc: ~\n"),
        ("a: true\n", "a: TRUE\n"),
        (
            "a: 16\nc: 1.10\ne: 0.5\nf: +7\ng: 1500.0\n",
            "a: 0x10\nc: 1.1\ne: .5\nf: 7\ng: 1.5e+3\n",
        ),
        (
            "a: 18446744073709551615\nb: 0xFFFFFFFFFFFFFFFF\n",
            "a: 0xffffffffffffffff\nb: 18446744073709551615\n",
        ),
        ("a: .inf\nb: .NaN\nc: -.INF\n", "a: +.Inf\nb: .nan\nc: -.inf\n"),
        ("a: 1e-999999999999\n", "a: 1e-999999999999\n"),
        ("a: !!binary aGVsbG8=\n", "a: !!binary |\n  aGVs\n  bG8=\n"),
        (
            "a: !!str text\nb: !!map {}\nc: !!int '7'\nd: !!bool 'true'\n",
            "a: text\nb: {}\nc: 7\nd: true\n",
        ),
        ("a: !!float 1\n", "a: 1.0\n"),
        (
            "a: 2003-07-16 14:28:11.2 Z\n",
            "a: !!timestamp 2003-07-16 14:28:11.2 Z\n",
        ),
        ("a: &x {b: 1}\nc: *x\n", "a: {b: 1}\nc: {b: 1}\n"),
        ("a: &x 1\nc: *x\n", "a: &y 1\nc: *y\n"),
        (
            "a: &x {b: 1, c: 2}\nd: {<<: *x, c: 3}\n",
            "a: {b: 1, c: 2}\nd: {b: 1, c: 3}\n",
        ),
        (
            "x: &x {b: 1}\ny: &y {b: 2, c: 3}\nd: {<<: [*x, *y]}\n",
            "x: {b: 1}\ny: {b: 2, c: 3}\nd: {b: 1, c: 3}\n",
        ),
        (
            "x: &x {b: 1}\ny: &y {<<: *x, c: 3}\nd: {<<: *y}\n",
            "x: {b: 1}\ny: {b: 1, c: 3}\nd: {c: 3, b: 1}\n",
        ),
        ("", "# only a comment\n"),
        ("", "---\n"),
        ("a: 1\n---\nb: 2\n", "---\na: 1\n...\n---\nb: 2\n"),
        (
            "? [a, b]\n: 1\n? {c: 1, d: 2}\n: 2\n",
            "? {d: 2, c: 1}\n: 2\n? [a, b]\n: 1\n",
        ),
        ("y: 1\nb: n\n", "'y': 1\nb: 'n'\n"),
        ("l: [b, a]\nm: {a: 1, b: 2}\n", "m: {b: 2, a: 1}\nl: [b, a]\n"),
    ] {
        assert_eq!(lines(old, new), [""; 0], "{old:?} {new:?}");
    }
}

#[test]
fn every_difference_is_one_line() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a: 1\nb: 2\nc: {d: x}\n",
            "c: {d: y}\na: 1\ne: 5\n",
            &["- b: 2", "~ c.d: x -> y", "+ e: 5"],
        ),
        ("a: {}\n", "a:\n", &["~ a: {} -> null"]),
        ("a:\n", "{}\n", &["- a: null"]),
        (
            "a: 1\nb: 'true'\nc: ''\n",
            "a: '1'\nb: true\nc:\n",
            &["~ a: 1 -> \"1\"", "~ b: \"true\" -> true", "~ c: \"\" -> null"],
        ),
        ("a: 1\n", "a: 1.0\n", &["~ a: 1 -> 1.0"]),
        ("a: '1.10'\n", "a: 1.10\n", &["~ a: \"1.10\" -> 1.10"]),
        (
            "a: 12345678901234567890123\nb: 9007199254740993\n",
            "a: 12345678901234567890124\nb: 9007199254740992\n",
            &[
                "~ a: 12345678901234567890123 -> 12345678901234567890124",
                "~ b: 9007199254740993 -> 9007199254740992",
            ],
        ),
        (
            "a: 0.1234567890123456789\n",
            "a: 0.1234567890123456788\n",
            &["~ a: 0.1234567890123456789 -> 0.1234567890123456788"],
        ),
        ("a: 010\n", "a: 8\n", &["~ a: 010 -> 8"]),
        (
            "a: 1e3\nb: 1_000\n",
            "a: 1000.0\nb: 1000\n",
            &["~ a: 1e3 -> 1000.0", "~ b: 1_000 -> 1000"],
        ),
        (
            "a: 'no'\non: 1\nb: '12:30:00'\n",
            "a: no\n'on': 1\nb: 12:30:00\n",
            &[
                "~ a: \"no\" -> no",
                "- on: 1",
                "~ b: \"12:30:00\" -> 12:30:00",
                "+ \"on\": 1",
            ],
        ),
        (
            "a: x\nb: ok\n",
            "a: 'x '\nb: \"o\\u200bk\"\n",
            &["~ a: \"x\" -> \"x \"", "~ b: \"ok\" -> \"o\\u200bk\""],
        ),
        ("a: |\n  x\n", "a: |-\n  x\n", &["~ a: \"x\\n\" -> \"x\""]),
        (
            "a: [1]\nb: {c: 1}\n",
            "a: 1\nb: [c]\n",
            &["~ a: [1] -> 1", "~ b: {c: 1} -> [c]"],
        ),
        (
            "a: !Ref x\nb: !!set {c}\nd: 1\n",
            "a: x\nb: {c: }\nd: !!float 1\n",
            &[
                "~ a: !Ref \"x\" -> x",
                "~ b: !!set {c: null} -> {c: null}",
                "~ d: 1 -> !!float \"1\"",
            ],
        ),
        ("a: !x%0Ay b\n", "a: b\n", &["~ a: \"!x\\ny\" \"b\" -> b"]),
        (
            "database.yml: {production: {port: 1}}\nl: [{c: 1}]\n1: a\n'1': a\n'': a\na b: a\nü: a\n",
            "database.yml: {production: {port: 2}}\nl: [{c: 2}]\n1: b\n'1': b\n'': b\na b: b\nü: b\n",
            &[
                "~ \"database.yml\".production.port: 1 -> 2",
                "~ l[0].c: 1 -> 2",
                "~ 1: a -> b",
                "~ \"1\": a -> b",
                "~ \"\": a -> b",
                "~ \"a b\": a -> b",
                "~ ü: a -> b",
            ],
        ),
        ("- a: 1\n- b\n", "- a: 2\n- b\n", &["~ [0].a: 1 -> 2"]),
        ("a\n", "b\n", &["~ the whole document: a -> b"]),
        ("[a, b, c]\n", "[x, a, b, c]\n", &["+ [0]: x"]),
        ("[a, b, c, d]\n", "[a, d]\n", &["- [1]: b", "- [2]: c"]),
        ("[a, b, c]\n", "[a, x, c, d]\n", &["~ [1]: b -> x", "+ [3]: d"]),
        (
            "s: [{name: a, v: 1}, {name: b, v: 1}]\n",
            "s: [{name: new, v: 9}, {name: a, v: 2}, {name: b, v: 1}]\n",
            &["~ s[0].v: 1 -> 2", "+ s[0]: {name: new, v: 9}"],
        ),
        (
            "s: [{name: a, v: 1, w: 1}]\n",
            "s: [{name: b, v: 2, w: 2}]\n",
            &["- s[0]: {name: a, v: 1, w: 1}", "+ s[0]: {name: b, v: 2, w: 2}"],
        ),
        (
            "s: [{name: a, v: 1, w: 1}]\n",
            "s: [{name: b, v: 1, w: 1}]\n",
            &["~ s[0].name: a -> b"],
        ),
        (
            "a: 1\n---\nb: 1\n",
            "a: 2\n---\nb: 1\n---\nc: 1\n",
            &["~ document 1, a: 1 -> 2", "+ document 3: {c: 1}"],
        ),
        ("a: 1\n---\nb: 1\n", "b: 1\n", &["- document 1: {a: 1}"]),
        ("a: &x {b: 1}\nc: *x\n", "a: {b: 1}\nc: {b: 2}\n", &["~ c.b: 1 -> 2"]),
        ("a: &x {b: 1}\nc: {<<: *x}\n", "a: {b: 1}\nc: {}\n", &["- c.b: 1"]),
        (
            "a: {'<<': {b: 1}}\n",
            "a: {b: 1}\n",
            &["- a.\"<<\": {b: 1}", "+ a.b: 1"],
        ),
        (
            "a: {<<: [{b: 1}, 2]}\n",
            "a: {b: 1}\n",
            &["- a.\"<<\": [{b: 1}, 2]", "+ a.b: 1"],
        ),
        ("? [a, b]\n: 1\n", "? [a, b]\n: 2\n", &["~ \"[a, b]\": 1 -> 2"]),
        ("a: 'b:'\n", "a: c\n", &["~ a: \"b:\" -> \"c\""]),
        ("a: \"\\e[31m\\u202e\"\n", "a: 1\n", &["~ a: \"\\x1b[31m\\u202e\" -> 1"]),
    ];
    for (old, new, expected) in cases {
        assert_eq!(lines(old, new), *expected, "{old:?} {new:?}");
    }
}

#[test]
fn items_and_documents_find_their_partner_at_another_place() {
    let object =
        |kind: &str, name: &str, port: u32| format!("kind: {kind}\nmetadata: {{name: {name}}}\nport: {port}\n");
    let (service, job) = (object("Service", "web", 1), object("Job", "web", 1));
    assert_eq!(
        lines(&format!("{service}---\n{job}"), &format!("{job}---\n{service}")),
        ["> document 1 (Service web): {kind: Service, metadata: {name: web}, port: 1} is now document 2"]
    );
    let (new_service, new_job) = (object("Service", "web", 3), object("Job", "web", 2));
    assert_eq!(
        lines(&format!("{service}---\n{job}"), &format!("{new_job}---\n{new_service}")),
        [
            "> document 1 (Service web): {kind: Service, metadata: {name: web}, port: 1} is now document 2",
            "~ document 1 (Service web), port: 1 -> 3",
            "~ document 2 (Job web), port: 1 -> 2"
        ]
    );
    let named = format!("{service}---\n{}", service.replace("name: web", "name: api"));
    assert_eq!(
        lines(&service, &named),
        ["+ document 2 (Service api): {kind: Service, metadata: {name: api}, port: 1}"]
    );
    let expected: &[(&str, &str, &[&str])] = &[
        ("[a, b, c, d]", "[d, a, b, c]", &["> [3]: d is now at [0]"]),
        (
            "[b, a, {a: 1, b: 2}, c]",
            "[b, a, c, {b: 2, a: 1}]",
            &["> [2]: {a: 1, b: 2} is now at [3]"],
        ),
        ("[a, a, b]", "[b, a, a]", &["> [2]: b is now at [0]"]),
        (
            "s: [{name: a, v: 1}, {name: b, v: 1}, {name: c, v: 1}]",
            "s: [{name: c, v: 2}, {name: a, v: 1}, {name: b, v: 1}]",
            &["> s[2]: {name: c, v: 1} is now at [0]", "~ s[2].v: 1 -> 2"],
        ),
        ("[a, b]", "[b, c]", &["- [0]: a", "+ [1]: c"]),
    ];
    for (old, new, expected) in expected {
        assert_eq!(lines(old, new), *expected, "{old} {new}");
    }
}

#[test]
fn a_difference_has_its_parts() {
    let report = read_both("x: 1\na: {b.c: [1]}\nd: 1\n", "a:\n  b.c:\n  - 2\nx: 1\ne: 1\n");
    let [changed, removed, added] = report.differences.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(changed.path, "a.\"b.c\"[0]".parse::<Path>().unwrap());
    assert_eq!((changed.document, changed.shown_path.as_str()), (None, "a.\"b.c\"[0]"));
    let What::Changed { old, new } = &changed.what else {
        panic!("{changed:?}")
    };
    let line = |shown: &ymlio_core::compare::Shown| (shown.text.clone(), shown.place.unwrap().line);
    assert_eq!((line(old), line(new)), (("1".into(), 2), ("2".into(), 3)));
    assert!(matches!(&removed.what, What::Removed(value) if line(value) == ("1".into(), 3)));
    assert!(matches!(&added.what, What::Added(value) if line(value) == ("1".into(), 5)));
    assert_eq!(added.path.steps(), [Step::Key("e".into())]);
}

#[test]
fn long_values_are_short() {
    let long = "word ".repeat(1000);
    let many: String = (0..30).map(|number| format!("{number}: some text, ")).collect();
    let old = format!(
        "text: {long}old end\nmap: {{name: web, {many}}}\nlist: [{}]\n",
        "some text, ".repeat(30)
    );
    assert_eq!(
        lines(&old, &format!("text: {long}new end\n")),
        [
            "~ text: …word word word old end -> …word word word new end",
            "- map: map with 31 keys (name web)",
            "- list: list with 30 items",
        ]
    );
    let shown = &lines(&format!("a: {long}\n"), &format!("a: \"x\\n{long}\"\n"))[0];
    assert!(shown.chars().count() < 200 && shown.contains('…'), "{shown}");
}

/// A break such as U+2028 is none for some programs, so the text is not only a text. It has to stay on one line anyway.
#[test]
fn a_difference_is_one_line_whatever_the_value_holds() {
    assert_eq!(lines("a: 1\n", "a: x\n\n  \u{2028}y\n"), ["~ a: 1 -> \"x\\n\\u2028y\""]);
}

#[test]
fn a_report_ends() {
    let text = |value: u32| {
        (0..=MOST_DIFFERENCES)
            .map(|number| format!("key{number}: {value}\n"))
            .collect::<String>()
    };
    let report = read_both(&text(1), &text(2));
    assert_eq!(
        (report.differences.len(), report.is_complete),
        (MOST_DIFFERENCES, false)
    );
}

#[test]
fn what_cannot_be_compared_is_refused() {
    for (text, code, line, message) in [
        ("a: 1\nb: c: d\n", "second-colon", 2, "a second"),
        ("a: *x\n", "unknown-alias", 1, "*x"),
        ("a: 1\nb: 2\na: 3\n", "double-key", 3, r#"the key "a" is there twice"#),
        ("0x10: 1\n16: 3\n", "double-key", 2, r#"the key "16" is there twice"#),
        ("a: &x [1, *x]\n", "endless-alias", 1, "contains itself"),
        ("a: &x {b: {<<: *x}}\n", "endless-alias", 1, "contains itself"),
        (
            "? [a]\n: 1\n? [a]\n: 2\n",
            "double-key",
            3,
            "the key [a] is there twice",
        ),
        (
            "a: 1\n---\nb: {c: 1, c: }",
            "double-key",
            3,
            r#"the key "c" is there twice"#,
        ),
    ] {
        let problem = refused(text);
        assert_eq!((problem.code, problem.place.unwrap().line), (code, line), "{text}");
        assert!(problem.message.contains(message), "{text}: {problem}");
    }
    assert_eq!(refused("{{- if .x }}\na: 1\n{{- end }}\n").code, "template");
}

/// Grows tenfold with every line.
fn laughs(end: u32) -> String {
    let mut text = format!("a0: &a0 [{end}]\n");
    for level in 1..=30 {
        let aliases = vec![format!("*a{}", level - 1); 10].join(", ");
        text.push_str(&format!("a{level}: &a{level} [{aliases}]\n"));
    }
    text
}

#[test]
fn aliases_that_explode_are_compared_at_once() {
    assert!(read_both(&laughs(1), &laughs(1)).differences.is_empty());
    let report = read_both(&laughs(1), &laughs(2));
    assert_eq!(
        (report.differences.len(), report.is_complete),
        (MOST_DIFFERENCES, false)
    );
    assert_eq!(read_both(&laughs(1), "a30: 1\n").differences.len(), 31);
    let mut text = String::from("m0: &m0 {k0: 1}\n");
    for level in 1..=1500 {
        text.push_str(&format!("m{level}: &m{level} {{<<: *m{}, k{level}: 1}}\n", level - 1));
    }
    assert_eq!(refused(&text).code, "too-large");
}

#[test]
fn deep_and_long_texts_are_compared() {
    let deep = |end: &str| format!("{}{end}{}", "[".repeat(50_000), "]".repeat(50_000));
    let report = read_both(&deep("1"), &deep("2"));
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].path.steps().len(), 50_000);
    let long = |changed: &str| {
        (0..20_000)
            .map(|number| {
                if number == 10_000 {
                    format!("- {changed}\n")
                } else {
                    format!("- {number}\n")
                }
            })
            .collect::<String>()
    };
    assert_eq!(
        lines(&long("10000"), &format!("- first\n{}", long("changed"))),
        ["+ [0]: first", "~ [10000]: 10000 -> changed"]
    );
    let none = read_both(
        &format!("[{}]", "a, ".repeat(1500)),
        &format!("[{}]", "b, ".repeat(1400)),
    );
    assert_eq!(
        (none.differences.len(), none.differences[0].to_string()),
        (MOST_DIFFERENCES, "~ [0]: a -> b".into())
    );
}
