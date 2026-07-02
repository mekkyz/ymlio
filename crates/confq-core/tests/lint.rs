//! What lint finds, what it ignores, and the output formats.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use confq_core::lint::{Checked, Finding, Format, Rule, check, lint, lint_as};
use confq_core::{Json, Kind, parse};
use std::collections::BTreeMap;

fn findings(text: &str) -> Vec<Finding> {
    let report = lint(text.as_bytes(), &[]).unwrap();
    assert_eq!(report.template, None, "{text}");
    report.findings
}

fn places(findings: &[Finding]) -> Vec<String> {
    let show = |finding: &Finding| format!("{}:{} {}", finding.place.line, finding.place.column, finding.rule);
    findings.iter().map(show).collect()
}

fn expect(cases: &[(&str, &[&str])]) {
    for (text, expected) in cases {
        assert_eq!(places(&findings(text)), *expected, "{text:?}");
    }
}

#[test]
fn traps_are_found() {
    expect(&[
        (
            "a: no\nb: Yes\nc: OFF\nd: [on, x, No]\n",
            &[
                "1:4 boolean-word",
                "2:4 boolean-word",
                "3:4 boolean-word",
                "4:5 boolean-word",
                "4:12 boolean-word",
            ],
        ),
        (
            "off: 1\non: push\njobs: {on: 1, jobs: 1}\n",
            &["1:1 boolean-word", "3:8 boolean-word"],
        ),
        (
            "no: Norway\nswitch:\n  on: 1\n",
            &["1:1 boolean-word", "3:3 boolean-word"],
        ),
        (
            "a: 1.10\npython: [3.9, 3.10, 3.11]\nkubernetes: 1.100\n",
            &["1:4 lost-zero", "2:15 lost-zero", "3:13 lost-zero"],
        ),
        (
            "version: 1.0\nappVersion: 0.10\nimage: {tag: 2.00}\nKUBE_VERSIONS: [0.50]\n",
            &["1:10 lost-zero", "2:13 lost-zero", "3:14 lost-zero", "4:17 lost-zero"],
        ),
        ("3.10: new\n2.0: old\n", &["1:1 lost-zero", "2:1 lost-zero"]),
        (
            "zip: 01234\nagent: 007\nday: 08\ndate: 01.10\nnumber: -012\nminute: 00\n",
            &[
                "1:6 leading-zero",
                "2:8 leading-zero",
                "3:6 leading-zero",
                "4:7 leading-zero",
                "5:9 leading-zero",
                "6:9 leading-zero",
            ],
        ),
        (
            "a: 12:30:00\nb: [22:22, 12:30]\nc: 52:54:00:12:34:56\nd: 12:30:00.5\n",
            &[
                "1:4 base-60",
                "2:5 base-60",
                "2:12 base-60",
                "3:4 base-60",
                "4:4 base-60",
            ],
        ),
        (
            "a: 1\nb: {c: 1, 'c': 2}\n\"a\": 3\n",
            &["2:11 duplicate-key", "3:1 duplicate-key"],
        ),
        ("a: 1\na: 2\na: 3\n", &["2:1 duplicate-key", "3:1 duplicate-key"]),
        ("~: 1\nnull: 2\n", &["2:1 duplicate-key"]),
        ("0x10: 1\n16: 2\n\"16\": 3\n", &["2:1 duplicate-key"]),
        ("x: &x name\n*x : 1\nname: 2\n", &["3:1 duplicate-key"]),
        (
            "a: *x\nb: [*.js, 1]\n*k : 1\n",
            &["1:4 unknown-alias", "2:5 unknown-alias", "3:1 unknown-alias"],
        ),
        ("a: *x\nb: &x 1\nc: *x\n", &["1:4 unknown-alias"]),
        ("a: &x 1\n---\nb: *x\n", &["3:4 unknown-alias"]),
        ("a: {<<: *x}\n", &["1:9 unknown-alias"]),
        (
            "a: 1\n---\na: no\n---\n- 1.10\n",
            &["3:4 boolean-word", "5:3 lost-zero"],
        ),
        ("ä: {ö: no}\n", &["1:8 boolean-word"]),
        ("a: 1\r\nb: no\r\n", &["2:4 boolean-word"]),
        ("\u{feff}a: no\n", &["1:4 boolean-word"]),
        ("a: no\n---\nb: c: d\n", &["1:4 boolean-word", "3:5 syntax"]),
        ("a: no\nb: c: no\nd: no\n", &["1:4 boolean-word", "2:5 syntax"]),
        (
            "a: 1e-5\nb: 1_000\nc: 0o17\nd: 0b101\ne: -0x1F\nf: 1_000.5\ntag: 12e4567\n",
            &[
                "1:4 number-or-text",
                "2:4 number-or-text",
                "3:4 number-or-text",
                "4:4 number-or-text",
                "5:4 number-or-text",
                "6:4 number-or-text",
                "7:6 number-or-text",
            ],
        ),
        (
            "id: 12345678901234567891\nserver: 9007199254740993\n",
            &["1:5 rounded-number", "2:9 rounded-number"],
        ),
        (
            "image: {{ image }}\nl:\n  - {{ no }}\n  - no\n",
            &["1:8 template-braces", "3:5 template-braces", "4:5 boolean-word"],
        ),
        (
            "target-version: 3.10\nminVersion: 1.20\nimage_tag: 0.10\ntarget: 3.10\nl: [22.04, 22.10]\n",
            &[
                "1:17 lost-zero",
                "2:13 lost-zero",
                "3:12 lost-zero",
                "4:9 lost-zero",
                "5:12 lost-zero",
            ],
        ),
        (
            "- {name: a, value: 1.10, version: 119.25}\n- {name: b, value: 12.50, version: 120.10}\n",
            &["1:20 lost-zero", "2:20 lost-zero", "2:36 lost-zero"],
        ),
        (
            "color: #fff\nlist:\n  - #A0B1C2 \n",
            &["1:8 lost-color", "3:5 lost-color"],
        ),
    ]);
}

#[test]
fn what_is_fine_gives_no_alarm() {
    for text in [
        "",
        "# no: 1.10\n",
        "a: 'no'\nb: \"1.10\"\nc: '007'\nd: '12:30:00'\n'on': 1\ne: '1e3'\nf: '12345678901234567891'\ng: '#fff'\n",
        "a: |\n  no\nb: >-\n  1.10\n",
        "a: !!str no\nb: !!str 1.10\nc: !!int 010\n",
        "a: true\nb: False\nc: null\nd: ~\n",
        "x: 1\ny: 2\nn: 3\nanswer: y\n",
        "a: no way\nb: on time\nc: yEs\nd: nO\n",
        "name: x\non: push\njobs: {}\n",
        "price: 2.50\ncpus: 1.50\ntimeout: 10.0\nratio: 0.50\nmaxWeight: 3.10\nCPU_LIMIT: 1.50\n",
        "a: 1.0\nb: 0.10\nc: 1.250\nd: 3.14150\ne: 10.00\nf: -1.10\ng: 1.1\nh: 1.101\n",
        "conversion: 2.0\n",
        "target: 99.90\nsla: 99.50\nrelease_delay: 0.50\ntag_ratio: 0.20\nexamples: [99.99, 150.50]\n",
        "p95: 120.50\nlatency: 12.50\nmedian_ms: 3.10\n",
        "items:\n  - {id: 1, value: 857.22}\n  - {id: 2, value: 863.50}\n",
        // displayed the same way by every program
        "maximum: 9223372036854775000\n",
        // a space around a colon, a hyphen without a line break after it, and a sign that joins letters
        "oc: Mastodon\u{202f}:\u{202f}consignas\nfi: tai -\u{2060}varoitukseen\nml: \u{d28}\u{d4d}\u{200d}\n",
        "version: 3\na: 10\nb: 0\nc: 100\n",
        "mode: 0644\ndefaultMode: 0400\numask: 022\nfile_permissions: 0755\nmode2: {mode: 04755}\n",
        "a: 0.5\nb: 0\nc: -0.25\n",
        "a: 0x1F\nb: 1.5e+3\nc: 1.0e-5\nd: .inf\ne: 1.5\n",
        "a: 2024-01-01\nb: 2024-01-01T12:30:00Z\nc: 2024-01-01 12:30:00\n",
        "a: 08:30\nb: 12:75\n",
        "a: 8080:80\nb: 3306:3306\nc: 127.0.0.1\nd: ::1\ne: 1.2.3\n",
        "a: {b: 1}\nc: {b: 1}\n",
        "1: a\n'1': b\n",
        "a: 1\nA: 2\n",
        "a: 1\n---\na: 1\n",
        "x: &x {a: 1}\ny: &y {b: 1}\nz:\n  <<: [*x, *y]\n",
        "x: &x {a: 1}\ny:\n  <<: *x\nz:\n  - <<: *x\n  - <<: *x\n---\nx: &x {a: 1}\nz: {<<: {<<: *x}}\n",
        "steps:\n  <<: << parameters.before >>\n  <<: << parameters.after >>\n",
        "a: &x 1\nb: *x\nc: &x 2\nd: *x\ne: &s [*s]\n",
        "a: 1\nb: &x {c: 1}\nd: *x\ne: *x\n",
        "a: '*.js'\nb: x*y\n",
        "a: 👨\u{200d}👩\u{200d}👧 ok\n",
        "a: 🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}\n",
        "a: ❤️\n",
        "a: می\u{200c}خواهم\nمی\u{200c}خواهم: 1\n",
        "a: क्\u{200d}ष\n",
        "a: \"שלום\u{200f}!\"\n",
        "a: \"مرحبا \u{2068}x\u{2069}\"\n",
        "a: ภาษา\u{200b}ไทย\n",
        "km: \"\u{200b}\u{1780}\u{1798} \u{200b}(\u{200b}\u{1781}\u{200b})\u{200b}\"\n",
        "lo: \u{200b}\u{ea5}\nmy: \u{1019}\u{200b} \u{1019}\n",
        "a: \"Attention\u{a0}: 10\u{a0}000\u{202f}€ «\u{a0}non\u{a0}»\"\n",
        "a: \u{3000}日本\n日\u{3000}本: 1\n",
        "a: Donau\u{ad}dampf\n",
        "a: 1 # no\u{a0} \u{200b}problem\n# \u{a0}x\n",
        "a: \"\\u200b\\u00a0\\u202e\"\n",
        "\u{feff}a: 1\n",
        "a:\nb: ''\n",
        "? [a, b]\n: 1\n? [a, b]\n: 2\n",
        "!!set {a, b}\n",
        "id: 9007199254740992\nlarge: 12345678901234567168\n",
        "a: #TODO\nb: # fff\nc: x#fff\nd: x #fff\ne: #fffff\nf: #fff\n  g: 1\n",
        "if: ${{ github.ref }}\na: \"{{ x }}\"\n",
    ] {
        assert_eq!(places(&findings(text)), [""; 0], "{text:?}");
    }
}

#[test]
fn hidden_characters_are_found_where_they_do_harm() {
    expect(&[
        ("na\u{200b}me: 1\n", &["1:3 invisible-character"]),
        ("a: o\u{200b}k\n", &["1:5 invisible-character"]),
        ("a: |\n  one\n  t\u{2060}wo\n", &["3:4 invisible-character"]),
        ("a: | # \u{200b}\n  one\n", &[]),
        ("a: 'x' \nb: \"\u{200d}x\"\n", &["2:5 invisible-character"]),
        ("a: 1\n\u{a0}\u{a0}b: 2\n", &["2:1 invisible-character"]),
        ("a\u{a0}b: 1\n", &["1:2 invisible-character"]),
        ("a: b\u{a0}\n", &["1:5 invisible-character"]),
        ("a: b \u{a0}c\n", &["1:6 invisible-character"]),
        ("a:\u{a0}b\n", &["1:3 invisible-character"]),
        ("a\u{ad}b: 1\n", &["1:2 invisible-character"]),
        ("a: 1\n\u{feff}b: 1\n", &["2:1 invisible-character"]),
        (
            "a: x\u{202e}y # \u{2066}z\n",
            &["1:5 invisible-character", "1:10 invisible-character"],
        ),
        ("a: \"שלום\u{202e}\"\n", &["1:9 invisible-character"]),
        (
            "a: 'x\u{2028}y'\nb: 1 # \u{85}\n",
            &["1:6 invisible-character", "2:8 invisible-character"],
        ),
        ("a: x\u{200e}y\n", &["1:5 invisible-character"]),
        ("a: שלום\u{200f}!\nb: x\u{200f}y\n", &["2:5 invisible-character"]),
        ("a: x\u{e0041}\n", &["1:5 invisible-character"]),
        ("a: 1 # \u{200b}\nb: \u{200b}x\n", &["2:4 invisible-character"]),
        ("a: 1\r\nb: \u{200b}x\r\n", &["2:4 invisible-character"]),
        ("\u{feff}a: \u{200b}x\n", &["1:4 invisible-character"]),
        ("a: 1\nb: ä\x07\n", &["2:5 invisible-character"]),
        (
            "\u{1780}\u{200b} x: 1\nb: a\u{200b}b\n",
            &["1:2 invisible-character", "2:5 invisible-character"],
        ),
    ]);
    // one finding per value and character
    let many = findings("a: 'x\u{200b}y\u{200b}\u{2060}\u{200b}'\nb: x\u{200b}\n");
    let expected = [
        "1:6 invisible-character",
        "1:9 invisible-character",
        "2:5 invisible-character",
    ];
    assert_eq!(places(&many), expected);
    assert!(many[0].message.ends_with("It appears 3 times.") && !many[1].message.contains("times"));
    let broken = findings("x: 1\ny:\u{a0}b\n");
    assert!(places(&broken).contains(&"2:3 invisible-character".to_string()));
    assert!(
        broken
            .iter()
            .any(|finding| finding.message.contains("the reason for the error"))
    );
}

#[test]
fn messages_say_what_happens_and_what_helps() {
    for (text, message, fix) in [
        (
            "a: no\n",
            "Programs with YAML 1.1 read no as false, others read it as text.",
            "Write \"no\" in quotes if it is a text, or false if it is a switch.",
        ),
        (
            "On: 1\n",
            "Programs with YAML 1.1 read On as true, others read it as text.",
            "Write \"On\" in quotes.",
        ),
        (
            "a: 1.10\n",
            "This is read as a number, so 1.10 becomes 1.1.",
            "Write \"1.10\" in quotes if it is a version or a name.",
        ),
        (
            "version: 20.0\n",
            "This is read as a number, so 20.0 can become 20.",
            "",
        ),
        (
            "a: 0123\n",
            "Programs with YAML 1.1 read this as an octal number, others as a decimal one.",
            "Write it in quotes if it is a text, or without the zero if it is a number.",
        ),
        (
            "a: 007\n",
            "This is read as a number, so it loses the zero at the start.",
            "",
        ),
        (
            "a: 000\n",
            "This is read as a number, so it loses the zero at the start.",
            "",
        ),
        (
            "a: 089\n",
            "Some programs read this as a number without the zero, others as text.",
            "",
        ),
        (
            "a: 01.10\n",
            "This is read as a number, so it loses the zero at the start.",
            "",
        ),
        (
            "a: 00.50\n",
            "This is read as a number, so it loses the zero at the start.",
            "",
        ),
        (
            "a: 00.0\n",
            "This is read as a number, so it loses the zero at the start.",
            "",
        ),
        (
            "a: 12:30:00\n",
            "Programs with YAML 1.1 read 12:30:00 as the number 45000.",
            "Write \"12:30:00\" in quotes.",
        ),
        (
            "a: 22:22\n",
            "Programs with YAML 1.1 read 22:22 as a number, such as 1342.",
            "Write \"22:22\" in quotes.",
        ),
        (
            "a: -1:30\n",
            "Programs with YAML 1.1 read -1:30 as a number, such as -90.",
            "",
        ),
        (
            "a: 12:30.5\n",
            "Programs with YAML 1.1 read 12:30.5 as a number, such as 750.5.",
            "",
        ),
        (
            "a: 1\na: 2\n",
            "The key a is already on line 1, so one of the two values is lost or the file is refused.",
            "Remove one of them or rename it.",
        ),
        (
            "a: *x\n",
            "There is no anchor &x above *x in this document, so the file cannot be read.",
            "Put &x in front of the value to repeat, or write '*x' in quotes if it is a text.",
        ),
        (
            "a: b\u{a0}\n",
            "The invisible character U+00A0 (no-break space) is part of this value, so it is not the text that you see.",
            "Type a normal space.",
        ),
        (
            "a\u{200b}: b\n",
            "The invisible character U+200B (zero width space) is part of this key, so programs do not find the key.",
            "Delete it.",
        ),
        (
            "a: \0\n",
            "The control character U+0000 is not allowed in YAML, so the file cannot be read.",
            "Delete it.",
        ),
        (
            "a: 1e-05\n",
            "Programs with YAML 1.2 read this as a number, others read it as text.",
            "Write it in quotes if it is a text, or with a point and a sign, such as 1.0e+3, if it is a number.",
        ),
        (
            "a: 12e3\n",
            "Programs with YAML 1.2 read this as a number, others read it as text.",
            "Write it in quotes if it is a text, or with a point and a sign, such as 1.0e+3, if it is a number.",
        ),
        (
            "a: 1e400\n",
            "Programs with YAML 1.2 read this as an infinite number, others read it as text.",
            "Write it in quotes if it is a text, or with normal digits if it is a number.",
        ),
        (
            "a: 1_000\n",
            "Programs with YAML 1.1 read this as a number, others read it as text.",
            "Write it in quotes if it is a text, or with normal digits if it is a number.",
        ),
        (
            "id: 123456789012345678\n",
            "JavaScript and other programs that round large numbers read another number here.",
            "Write it in quotes if it is an id.",
        ),
        (
            "color: #fff\n",
            "The # starts a comment, so this value is empty and the color is lost.",
            "Write the color in quotes, together with its #.",
        ),
        (
            "a: b: c\n",
            "This is not valid YAML: this value has a colon with a space, so it looks like a second key.",
            "Put the whole value in double quotes.",
        ),
    ] {
        let found = findings(text);
        assert_eq!(found.len(), 1, "{text:?}: {found:?}");
        assert_eq!(found[0].message, message);
        assert!(fix.is_empty() || found[0].fix == fix, "{text:?}: {}", found[0].fix);
    }
}

#[test]
fn a_finding_knows_its_end() {
    let text = "ä: no # x\nb: \"a\u{200b}\"\n";
    let pieces: Vec<_> = findings(text)
        .iter()
        .map(|finding| {
            (
                text.get(finding.place.offset..finding.end.offset).unwrap(),
                finding.end.column,
            )
        })
        .collect();
    assert_eq!(pieces, [("no", 6), ("\u{200b}", 7)]);
}

#[test]
fn files_that_are_no_text_or_no_yaml_give_one_finding() {
    for (content, place, message) in [
        (&b"a: ok\nb: \xff\n"[..], "2:4 syntax", "not UTF-8"),
        (b"\xff\xfea\0", "1:1 syntax", "not UTF-8"),
        (b"a:\n\tb: 1\n", "2:1 syntax", "tab"),
        (b"a: 1\nb: 'x\nc: 1\n", "2:4 syntax", "never closed"),
        (b"a: [1, 2\n", "1:4 syntax", "never closed"),
    ] {
        let found = lint(content, &[]).unwrap().findings;
        assert_eq!(places(&found), [place]);
        assert!(found[0].message.contains(message), "{}", found[0].message);
        assert!(lint(content, &[Rule::Syntax]).unwrap().findings.is_empty());
    }
}

#[test]
fn a_missing_space_gets_a_note_where_the_text_can_be_read() {
    let dash = |line: usize| {
        (
            line,
            "a space is missing after the dash of \"-\"...\"\", so this is a text and not a list",
        )
    };
    let colon = |line: usize| {
        let message = "a space is missing after the colon, add it, many programs refuse the text without it";
        (line, message)
    };
    for (text, expected) in [
        ("x:\n  -\"a\"\n  -\"b\"\n", vec![dash(2)]),
        ("x:\n  # c\n  -\"a\"\n\n  -'b' # d\ny:\n  -\"c\"\n", vec![dash(3)]),
        ("- x:\r\n    -\"a\"\r\n    - b\r\n", vec![dash(2)]),
        ("-\"a\"\n", vec![dash(1)]),
        ("x: 1\ny: {a:{b: 1}, c:[2]}\nz:\n  -\"a\"\n", vec![dash(4), colon(2)]),
        ("x:\n  -Xmx1g\n  -Xms2g\n", vec![]),
        ("x:\n  -\"a\"\n  or b\n", vec![]),
        ("x:\n  -\"a\": 1\n", vec![]),
        ("x: -\"a\" -\"b\"\n", vec![]),
        ("x: |\n  -\"a\"\n", vec![]),
        ("x: [\n  -\"a\",\n  \"b\":{c: 1}]\n", vec![]),
        ("x:\n  -\"a\"\ny: \"\n", vec![]),
    ] {
        let report = lint(text.as_bytes(), &[]).unwrap();
        let notes = report.notes.iter();
        let notes: Vec<_> = notes
            .map(|note| (note.place.unwrap().line, note.message.as_str()))
            .collect();
        assert_eq!(notes, expected, "{text:?}");
    }
}

const BASES: &str = "a: &a {x: 1, a: 1}\nb: &b {x: 2, b: 2}\nc: &c {x: 3, b: 3}\nweb:\n";

#[test]
fn several_merge_keys_in_one_map_are_found() {
    let list = |last: &str, first: &str| {
        format!(
            "Write one with a list: <<: [{last}] keeps the values of PyYAML, Ruby and Helm, <<: [{first}] those of \
             js-yaml 4."
        )
    };
    let no_names = "Write one with a list of these maps. If two have the same key, most programs take the first one.";
    let long = "l: &a_very_long_name_for_an_anchor {a: 1}\nm: &another_very_long_name_for_an_anchor {a: 2}\n";
    for (web, expected, fix) in [
        ("  <<: *a\n  <<: *b\n", vec!["6:3"], list("*b, *a", "*a, *b")),
        (
            "  <<: *a\n  <<: *b\n  own: 1\n  <<: *c\n",
            vec!["6:3", "8:3"],
            list("*c, *b, *a", "*a, *b, *c"),
        ),
        (
            "  <<: [*a, *b]\n  <<: *c\n",
            vec!["6:3"],
            list("*c, *a, *b", "*a, *b, *c"),
        ),
        (
            "  <<: *a\n  <<: *b\n  <<: *a\n",
            vec!["6:3", "7:3"],
            "Write one with a list: <<: [*a, *b].".into(),
        ),
        ("  <<: *a\n  <<: *a\n", vec!["6:3"], "Remove one of them.".into()),
        // the two aliases have one name and stand for two maps
        ("  <<: *a\n  k: &a {z: 1}\n  <<: *a\n", vec!["7:3"], no_names.into()),
        ("  <<: *a\n  <<: {password: hunter2}\n", vec!["6:3"], no_names.into()),
        (
            "  <<: *all\n  <<: *c\nall: &all [*a, *b]\n",
            vec!["5:7", "6:3"],
            no_names.into(),
        ),
        (
            "  - &all [*a, *b]\n  - <<: *all\n    <<: *c\n",
            vec!["7:5"],
            no_names.into(),
        ),
        (
            &format!(
                "  1: 1\n{long}n:\n  <<: *a_very_long_name_for_an_anchor\n  <<: *another_very_long_name_for_an_anchor\n"
            ),
            vec!["10:3"],
            no_names.into(),
        ),
        (
            "  <<: *a\n  <<: *b # confq: ignore duplicate-key\n",
            vec![],
            String::new(),
        ),
    ] {
        let found = findings(&format!("{BASES}{web}"));
        let places: Vec<_> = found
            .iter()
            .map(|finding| format!("{}:{}", finding.place.line, finding.place.column))
            .collect();
        assert_eq!(places, expected, "{web}");
        for finding in found.iter().filter(|finding| finding.rule == Rule::DuplicateKey) {
            assert_eq!(finding.fix, fix, "{web}");
            assert!(!finding.message.contains("hunter2"), "{}", finding.message);
        }
    }
    for (second, harm) in [
        ("*b", "some programs refuse the file, and others lose keys"),
        ("*a", "some programs refuse the file"),
    ] {
        let message = &findings(&format!("{BASES}  <<: *a\n  <<: {second}\n"))[0].message;
        assert_eq!(message, &format!("The merge key << is already on line 5, so {harm}."));
    }
    let template = format!("{BASES}  <<: *a\n  {{{{- if .x }}}}\n  <<: *b\n  {{{{- end }}}}\n");
    assert!(lint(template.as_bytes(), &[]).unwrap().findings.is_empty());
}

/// The values of `web`, like Ruby if the last `<<` counts, and else like js-yaml 4.
fn read_web(text: &str, last_counts: bool) -> BTreeMap<String, String> {
    let tree = parse(text).valid().unwrap();
    let web = tree.find(0, &"web".parse().unwrap()).unwrap().value;
    let (merges, own): (Vec<_>, Vec<_>) = tree.entries(web).partition(|(key, _)| tree.value(*key) == "<<");
    let mut merges: Vec<_> = merges.into_iter().map(|(_, value)| value).collect();
    if last_counts {
        merges.reverse();
    }
    let maps = merges.into_iter().flat_map(|value| match tree.node(value).kind {
        Kind::List => tree.children(value).collect(),
        _ => vec![value],
    });
    let entries = own
        .into_iter()
        .chain(maps.flat_map(|map| tree.entries(tree.resolve(map).unwrap()).collect::<Vec<_>>()));
    let mut values = BTreeMap::new();
    for (key, value) in entries {
        values
            .entry(tree.value(key).into_owned())
            .or_insert_with(|| tree.value(value).into_owned());
    }
    values
}

#[test]
fn one_merge_key_with_a_list_keeps_the_values() {
    for merges in [
        "  <<: *a\n  <<: *b\n",
        "  <<: *a\n  <<: *b\n  <<: *c\n",
        "  <<: [*a, *b]\n  <<: *c\n",
        "  <<: *c\n  <<:\n    - *b\n    - *a\n",
        "  <<: *a\n  <<: *b\n  <<: *a\n",
    ] {
        let before = format!("{BASES}{merges}  own: x\n");
        let fix = &findings(&before)[0].fix;
        let lists: Vec<_> = fix
            .split("<<: [")
            .skip(1)
            .map(|part| part.split(']').next().unwrap())
            .collect();
        for (list, last_counts) in lists.iter().cycle().zip([true, false]) {
            let after = format!("{BASES}  <<: [{list}]\n  own: x\n");
            assert_eq!(
                read_web(&after, last_counts),
                read_web(&before, last_counts),
                "{merges}{list}"
            );
        }
        let is_same = read_web(&before, true) == read_web(&before, false);
        assert_eq!(lists.len(), if is_same { 1 } else { 2 }, "{merges}");
    }
}

#[test]
fn thousands_of_merge_keys_in_one_map_do_not_take_long() {
    let start = std::time::Instant::now();
    let text = format!("{BASES}{}", "  <<: *a\n  <<: *b\n".repeat(3000));
    assert_eq!(findings(&text).len(), 5999);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn templates_are_not_checked_but_broken_workflows_are() {
    let template = |text: &str| lint(text.as_bytes(), &[]).unwrap().template.map(|place| place.line);
    assert_eq!(template("a: no\n{{- if .x }}\nb: no\n{{- end }}\n"), Some(2));
    assert_eq!(template("{{ if x }}\na: 1\n{{ end }}\nb: c: d\n"), Some(2));
    assert_eq!(template("{% if x %}\na: 1\n{% endif %}\n"), Some(1));
    assert_eq!(template("a: {{ x }}\nb: \"{{ y }}\"\n"), None);
    assert_eq!(template("a: 1\nb: {{ .Values.x }}\n"), Some(2));
    assert_eq!(template("a: 1\n<% if ENV['X'] %>\n  b: 2\n<% end %>\n"), Some(2));
    assert_eq!(
        template("a: <%= Set.blob(\n  filename: \"a.jpg\",\n  type: \"image/jpeg\"\n) %>\n"),
        Some(2)
    );
    assert_eq!(template("a: <%= ENV['X'] %>\nb: \"{{ .x }}\"\n"), None);
    assert_eq!(places(&findings("a: \"{{ x }}\"\nb: c: d\n")), ["2:5 syntax"]);
    assert_eq!(places(&findings("if: ${{ contains(x, 'a: b') }}\n")), ["1:23 syntax"]);
    let lamp = "- alias: \"Lamp\n  when: >\n    {{ is_state(\"a\", \"b\") }}\n  to: \"on\"\n";
    assert_eq!(places(&findings(lamp)), ["1:10 syntax"]);
    // the lines around the action become one line
    let joined = "a: x/{{ if .x -}}\nv2\n{{- else -}}\nv1\n{{- end }}\nb: 1\n";
    assert_eq!(template(joined), Some(2));
    // git leaves these lines, and they are right in no template
    for (text, line) in [
        ("a: >\n  {% if x -%}\n<<<<<<< HEAD\n", "3:1 syntax"),
        (
            "{{- if .x }}\na: 1\n<<<<<<< HEAD\nb: 1\n=======\nb: 2\n>>>>>>> x\n{{- end }}\n",
            "3:1 syntax",
        ),
        ("a: {{ .x -}}\n<<<<<<< HEAD\nb: 1\n", "2:1 syntax"),
    ] {
        assert_eq!(
            (places(&findings(text)), template(text)),
            (vec![line.to_string()], None),
            "{text:?}"
        );
        let mark = findings(text).remove(0);
        assert!(mark.message.contains("a mark of a merge conflict in git"));
    }
    assert_eq!(
        template("{{- /*\n=======\nweb\n======= */}}\n{{ if x }}\na: |\n  =======\n{{ end }}\n"),
        Some(1)
    );
    // a program that shows a template can still ask for what is certain
    let tree = parse("{{- if .x }}\na: no\n{{- else }}\na: {{ .no }}\n{{- end }}\n");
    assert!(tree.is_template() && tree.problems().is_empty());
    assert_eq!(places(&check(&tree)), ["2:4 boolean-word"]);
    let tree = parse("{{- if .x }}\na: {{ .y }} #fff\nb: {{- .y }} #fff\nc:\n  {{- .y }} #fff\n{{- end }}\n");
    assert!(tree.is_template() && check(&tree).is_empty(), "{:?}", check(&tree));
}

#[test]
fn a_likely_mistake_in_a_template_is_named_and_is_no_finding() {
    let likely = |text: &str| {
        let report = lint(text.as_bytes(), &[]).unwrap();
        assert!(report.findings.is_empty() && report.template.is_some(), "{text}");
        report.likely
    };
    let around = |lines: &str| format!("{{{{- if .x }}}}\nkind: Pod\nspec:\n{lines}\n{{{{- end }}}}\n");
    for (lines, place, message) in [
        ("  image hunter2\n  b: 1", "4:3", "a colon is missing"),
        (
            "  image:{{ .Values.hunter2 }}\n  b: 1",
            "4:9",
            "a space is missing after the colon",
        ),
        (
            "  a: \"hunter2\n  b: \"c\"",
            "4:6",
            "the quote that starts here is not closed",
        ),
        (
            "  a: [hunter2, b\n  b: 1",
            "4:6",
            "the bracket that starts here is not closed",
        ),
        (
            "  a: \"b\" hunter2\n  b: 1",
            "4:10",
            "there is more text after the end of the value",
        ),
        (
            "  a: {user: b, pw: my hunter2: c}",
            "4:23",
            "a comma is missing on this line",
        ),
        ("  a: hunter2\n\tb: 1", "5:1", "a tab is used for the indentation"),
        ("  a: hunter2\n   b: 1", "5:4", "this line has 3 spaces"),
        (
            "  - hunter2\n  {{- if .y }}\n  b: 1\n  {{- end }}",
            "6:3",
            "but it has no dash",
        ),
        // the line below is right then, so its spaces are not the mistake
        (
            "  env:\n  -name: hunter2\n    value: x",
            "5:4",
            "a space is missing after the dash",
        ),
        (
            "  env:\n    - name: b\n      value: x\n    -name: hunter2\n    {{- if .y }}\n      value: x\n    {{- end }}",
            "7:6",
            "a space is missing after the dash",
        ),
        (
            "  - name: b\n -name: hunter2",
            "5:3",
            "a space is missing after the dash",
        ),
        (
            "  a: 1\n  {{- if .y }}\n  - hunter2\n  {{- else }}\n  b: 1\n  {{- end }}",
            "6:3",
            "starts with a dash",
        ),
    ] {
        let text = around(lines);
        let found = likely(&text).unwrap_or_else(|| panic!("nothing in {text}"));
        assert_eq!(format!("{}:{}", found.place.line, found.place.column), place, "{text}");
        assert!(found.message.contains(message), "{} in {text}", found.message);
        assert!(
            !format!("{} {}", found.message, found.fix).contains("hunter2"),
            "{found:?}"
        );
    }
    for right in [
        // only one of the two branches is ever there
        "  - a:\n{{- if .y }}\n      b: 1\n    c: 1\n{{- else }}\n      d: 1\n{{- end }}",
        "  - a: 1\n{{- else }} []",
        "{{- range .y }}\n  - a: 1\n{{- end }}\n{{- if not .y }}\n  []\n{{- end }}",
        "{{- range .y }}\n  - a: 1\n{{- end }}\n{{- if not .y }}\n  []\n{{- end }}\nb c\nd: 1",
        "  a: [\"b\"{% if y %}, \"c\"{% endif %}]",
        // the action can write a line break, a map or a whole file
        "  a:{{ .y | toYaml | nindent 4 }}\n  b: 1",
        "  a:{{ include \"y\" . }}\n  b: 1",
        "  - {{ toYaml .y | indent 4 | trim }}\n    b: 1",
        "  a: 1\n{{ .Files.Get \"y\" }}\n  - b",
        "  a:{{` y`}}\n  b: 1",
        "  a:{{ $y }}\n  b: 1",
        "  a: 1\n  {{- if .y }}\n  {{- .z | nindent 2 }}: 1\n  {{- end }}",
        "  a: |\n    b\n{{ .y | indent 4 }} c",
        "  a: 1\n{{- .y | nindent 2 }}\n  - b",
        "  a: [\"b\"{{ $y }}]",
        "  {{ $y }} b\n  c: 1",
        // {{- takes away the line break or the space before it
        "  a: {{ .y }}/\n  {{- .z }}:\n  {{- .x }}\n  b: 1",
        "  a: {{ .y }}: {{- .z }}",
        "  a: b\n\t{{- .y }}c",
        "  a: 1\n  b\n  {{- .y }}\n  c: 1",
        "  a: 1\n    {{ .y | nindent 2 }}: 1",
        "  a:{% set z = 1 %}\n    b: 1",
        // the text above is not in the columns of the result, or not all of it is known
        "{{ include \"y\" . | trim }}\n  - a: 1\n  b: 1",
        "  a:\n  {{ if .y -}}\n   - b: 1\n    {{- if .z }}\n    c: 1\n    {{- end }}\n  {{- end }}",
        "  a:\n    - b: 1\n{% if y %}      c: 1\n{% endif %}      d: 1\n      e: 1",
        "  a: {{ if .y }}|{{ else }}b{{ end }}\n    c: d",
        "  a:{{ .Text }}\n  b: 1",
        "  a: 1\n  b\n  {%- if y %}: x{% endif %}\n\n  c: 1",
        "  {{ if .y }}\n    a: 1\n  {{ end }}  b:\n      - c\n    d: 1",
        "  a: {{ ternary \"\" \"[]\" .y }}\n    {{- range .z }}\n    - {{ . }}\n    {{- end }}",
        // the text of the action starts with a line break
        "  a:\n    b: [c]\n    {{- include \"env\" . | indent 4 }}\n    - name: d\n      value: 1",
        // the lines go on in what the action writes
        "  {{- include \"x.labels\" . | nindent 2 }}\n    b: 1\n    c: 1\n  d: 1",
        "  {{ include \"x.unindented\" . }}  # labels\n    b: 1\n    c: 1\n  d: 1",
        "  {{- if .y }}{{ include \"x\" . | nindent 2 }}{{ else }}{{ include \"z\" . | nindent 2 }}{{ end }}\n    b: 1",
        "  a:\n    {{- toYaml .y | nindent 4 }}\n      image: b\n    - name: c",
        "  a: {{ include \"x.labels\" . | nindent 2 }}\n    b: 1\n    c: 1\n  d: 1",
        "{{ printf \"%s: |\" .y | indent 2 }}\n    b=c\n    d\n  e: 1",
        "{{ .y }}name: b\n    value: 1",
        // a text goes on after an if
        "  a: java\n  {{- if .y }}\n    -Xmx1g\n  {{- end }}",
        "  a: server\n  {{- if .y }}\n    --debug # note: slow\n  {{- end }}",
        // another branch opens the map
        "  {{- if eq .y \"a\" }}\n  b: 1\n  {{- else if eq .y \"c\" }}\n  d:\n  {{- else }}\n  e: 1\n  {{- end }}\n  {{- if (eq \"c\" .y) }}\n    f: 1\n  {{- end }}",
        // it only stops the template
        "  - a: 1\n  {{- if .y }}\n  - b\n  {{- else }}\n  c: {{ required \"one of them\" nil }}\n  {{- end }}",
        // a line in an action
        "  a: |\n    b={{\n .y }}\n  c: 1",
        "  a: [[ b ]]-c\n  d: {{ .y }}",
        // the same condition twice
        "  {{- if .y }}\n  a: 1\n  {{- else }}\n  b:\n  {{- end }}\n  {{- if .z }}\n  c: 1\n  {{- end }}\n  {{- if not .y }}\n    d: 1\n  {{- end }}",
        "  x: 1\n{{- if .y }}\n  a:\n{{- else }}\n  b: 1\n{{- end }}\n{{- if .y }}\n    c: 1\n{{- end }}",
        "  x: 1\n{{- if .y }}\n  b: 1\n{{- else }}\n  a:\n{{- end }}\n{{- if not .y }}\n    c: 1\n{{- end }}",
        // another program replaces it
        "  a: 1\n  <volumes>\n  b: 1",
        "  a: 1\n  MORE_HERE\n  b: 1",
        "  - a\n  <volumes>\n  - b",
        // the line belongs to the one above
        "  a:\n    - one;\n{{- if .y }}\n      two;\n{{- end }}",
        "  a: {{ if .y -}}\n  b\n  {{- else -}}\n  c\n  {{- end }}",
        "  {{ if .y -}} a: {{- else -}} b: {{- end }}\n    c: 1",
        // a space after the dash is not enough here, so the advice could be wrong
        "  args:\n  -name\n  b: 1",
    ] {
        let text = around(right);
        assert_eq!(likely(&text), None, "{text}");
    }
    for other in [
        "{{< x >}}\na: 1\nb 2\nc: {{ .y }}\n",
        "{{> x }}\na: 1\nb 2\nc: {{ .y }}\n",
        "{{% x %}}\na: 1\nb 2\nc: {{ .y }}\n",
        // Helm removes the spaces at the start of a document
        "{{- if .x }}\n  a: 1\nb: 2\n{{- end }}\n",
        "{{- if .x }}\na: 1\n---\n  a: 1\nb: 2\n{{- end }}\n",
        "x: 1\n{{ if .off }}\na: 1\n{{ else if .on }}\nb:\n{{ else }}\nc: 1\n{{ end }}\n{{ if .on }}\n  d: 1\n{{ end }}\n",
        "{{ if .on }}\na:\n{{ else }}\nb: 1\n{{ end }}\n{{ if .off }}\nc: 1\n{{ end }}\n{{ if .on }}\n  d: 1\n{{ end }}\n",
        // Ansible removes the line break behind {% %} and leaves the spaces before it
        "a: {% if x %}\nb\n{% else %}\nc\n{% endif %}\nd: 1\n",
        "a: {# x #}\nb\nd: {{ y }}-z\n",
        "a:\n    b:\n    {% for i in l %}\n  - {{ i }}-x\n    {% endfor %}\n",
        "a: {{ x }}-y\nb:\n  {# c -#}\n     d: 1\n  e: 1\n",
        "a: {{ [] if l | length == 0 }}\n{% for i in l %}\n  - {{ i }}\n{% endfor %}\n",
        "a: {{ [] if l | length == 0 else '' }}\n{% for i in l %}\n  - {{ i }}\n{% endfor %}\n",
        // Ruby, Django and Liquid
        "a:\n  b: \"<%= ENV[\"C\"] %>\"\n<% if x %>\n  c: 1\n<% end %>\n",
        "a: {{ x }}-y\n{% comment %}\nb: c: d\n{% endcomment %}\ne: 1\n",
        "{{#if x}}\na 1\nb: 2\n{{/if}}\n",
        "{{ define \"x\" }}\na: 1\nb\nc: 2\n{{ end }}\n",
        "{{ \"{{\" }} if x {{ \"}}\" }}\na: 1\nb c\nd: 1\n",
        "{% if x %}\nenv:{% raw %}\n  a: 1{% endraw %}\n{% endif %}\n",
        "{% if x %}\na: |\n{% endif %}\n{% filter indent(2, true) %}\nsome words\n{% endfilter %}\n",
        "{% if x %}\n{% endif %}\na:\n  {{ b('c') }}\n    - d\n  e:\n    - f\n",
        "a: 1\n{% load_text as x %}\nsome words\n{% endload %}\nc: {{ .x }}\n",
        "l:\n{% for x in l %}\n- a: 1\n{% if y %}  b: 1\n{% endif %}  c: 1\n  d: 1\n{% endfor %}\n",
        "{% set help %}\nx: 1\nsome words\ny: 2\n{% endset %}\na: 1\n",
        "a: {{ x }}-y\n{= name =} b:\n  c: 1\n{!- if y !}\nd: 1\n{!- endif !}\n",
        // the action can write a key on the left
        "x: {{ .x }}-y\na:\n    b: 1\n{{ include \"x\" . }}\n  c: 2\n",
    ] {
        assert_eq!(likely(other), None, "{other}");
    }
    // it is clear where the lines of these actions are
    for wrong in [
        "a:\n{{ include \"x\" . | indent 2 }}\nb:\n  c: 1\n   d: 1\n",
        "x: {{ .x }}-y\na:\n    b: 1\n  c: 2\n  d: 3\n",
        "{{- if .x }}\n{{ .k }}: 1\na: 2\n  b: 3\n{{- end }}\n",
        "{{- if .x }}\na: 1\nb\n  {{- toYaml .y | nindent 2 }}\nc: 1\n{{- end }}\n",
    ] {
        assert!(likely(wrong).is_some(), "{wrong}");
    }
    // the line of the value above is counted from the start of the file
    let branch =
        "kind: {{ .Values.kind }}\na:\n  {{- if .Values.b }}\n  - c\n  {{- else }}\n  d: 1\n    e: 2\n  {{- end }}\n";
    assert!(likely(branch).unwrap().message.ends_with("the value on line 6"));
    // the comment above moves nothing, because the next line has no spaces
    assert!(likely("{{- /* x */ -}}\nkind: {{ .Values.x }}\nspec: 1\n  b: 1\n").is_some());
}

#[test]
fn values_in_a_template_get_a_note_without_the_value() {
    let values = |text: &str, ignored: &[Rule]| {
        let report = lint(text.as_bytes(), ignored).unwrap();
        assert!(report.findings.is_empty() && report.template.is_some(), "{text}");
        report.values
    };
    let text = "{{- if .x }}\na: no\nversion: 1.10\n{{- else }}\na: yes\nzip: 01234\nb: 22:22\nc: 1_234\n\
                d: 12345678901234567890\ne: #ff8800\nf: x\u{200b}y\n{{- end }}\ng: {{ .y }}\n";
    let found = values(text, &[]);
    assert_eq!(
        places(&found),
        [
            "2:4 boolean-word",
            "3:10 lost-zero",
            "5:4 boolean-word",
            "6:6 leading-zero",
            "7:4 base-60",
            "8:4 number-or-text",
            "9:4 rounded-number",
            "10:4 lost-color",
            "11:5 invisible-character",
        ]
    );
    for value in &found {
        let shown = format!("{} {}", value.message, value.fix);
        for secret in ["01234", "1_234", "12345678901234567890", "ff8800"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
    assert_eq!(
        places(&values("a: {{ .Values.x }}\nb: no\n", &[])),
        ["2:4 boolean-word"]
    );
    assert_eq!(
        places(&values("a: {{ .Values.x }}\nb: no\n# confq: ignore nothing\n", &[])),
        ["2:4 boolean-word"]
    );
    for right in [
        "{{ if .x }}\na: 1\n{{ else }}\na: 2\n{{ end }}\n",
        "{{ if .x }}\na: &b 1\n{{ end }}\nc: *d\n",
        "a: {{ .x }}\nb: on{{ .y }}\n{{ if .z }}\n{{ end }}\n",
        "{{ if .x }}\na: no\n  {{- .y }}\n{{ end }}\n",
        "name: {{ .x }}\non:\n  push:\n{{`\njobs:\n  a: 1\n`}}\n",
        "{{ define \"x\" }}\na: no\n{{ end }}\n",
        "{% if x %}\n{% endif %}\n{% set y %}\na: no\n{% endset %}\n",
        "{{ if .x }}\na: no # confq: ignore boolean-word\n{{ end }}\n",
        "a: 1.10\n{{- if .x -}}\n{{ .y }}\n{{- end }}\nb: 1\n",
        "a: 1.10\n{{- include \"tpl.suffix\" . }}\nb: 1\n",
        "a: 1.10\n{{- /* b */}}\n{{- .y }}\nc: 1\n",
        "a: 1.10\n{#- b -#}\n{{ y }}\nc: 1\n",
        "a: {{ .x }}\nb: 1.10\n  {{ .y }}\n",
        "a: {{ .x | replace \"\u{200b}\" \"\" }}-c\n",
        "a:\n{{ printf \"%s: |\" .x | indent 2 }}\n    b: no\n  c: 1\n",
        "a: {{ x }}\n{% unless y %}\nb: no\n{% endunless %}\n",
        "a: <%= x %>\n<% if y %>\nb: no\n<% end %>\nc: {{ .z }}\n",
        "a: 1.10\n{%- if x %}\n{{ x }}\n{%- endif %}\n\nb: {{ y }}\n",
        "a: 1\n<% if x %>\nb: no\n<% end %>\n",
        "a: no\n{{ if .x }}\nb 1\nc: 2\n{{ end }}\n",
    ] {
        assert!(values(right, &[]).is_empty(), "{right}");
    }
    assert!(values("a: {{ .Values.x }}\nb: no\n", &[Rule::BooleanWord]).is_empty());
}

#[test]
fn the_same_key_twice_in_a_template_gets_a_note_if_both_are_there_together() {
    let doubles = |text: &str| {
        let values = lint(text.as_bytes(), &[]).unwrap().values.into_iter();
        let keys: Vec<_> = values.filter(|value| value.rule == Rule::DuplicateKey).collect();
        keys.iter()
            .map(|key| (key.place.line, key.message.clone()))
            .collect::<Vec<_>>()
    };
    for (text, first, second) in [
        ("a: {{ .x }}\nsecret: 1\nb: 2\nsecret: 3\n", 2, 4),
        ("a: 1\n{{- if .x }}\na: 2\n{{- end }}\n", 1, 3),
        ("{{- if .x }}\na: 1\n{{- end }}\na: 2\n", 2, 4),
        (
            "{{- if .x }}\na: 1\n{{- if .y }}\nb: 1\n{{- else }}\na: 2\n{{- end }}\n{{- end }}\n",
            2,
            6,
        ),
        ("x:\n  a: 1\n  b:\n    {{- toYaml .y | nindent 4 }}\n  a: 2\n", 2, 5),
        ("- c: {{ .x }}\n  a: 1\n  b: 1\n  a: 2\n", 2, 4),
    ] {
        let found = doubles(text);
        assert_eq!(found.len(), 1, "{text}");
        assert_eq!(
            found[0],
            (second, format!("The same key is already on line {first} in this map")),
            "{text}"
        );
    }
    for right in [
        "{{- if .x }}\na: 1\n{{- else }}\na: 2\n{{- end }}\n",
        "{{- if .x }}\na: 1\n{{- else if .y }}\nb: 1\n{{- else }}\na: 2\n{{- end }}\n",
        "{{- if .x }}\na: 1\n{{- end }}\n{{- if not .x }}\na: 2\n{{- end }}\n",
        // the action starts the next item
        "l:\n{{- include \"x\" . }}\n  a: 1\n{{- include \"x\" . }}\n  a: 2\n",
        "l:\n  - b: 1\n    a: 1\n{{ include \"x\" . | indent 2 }}\n    a: 2\n",
        "l:\n{{ include \"x\" . }}\n  a: 1\n{{ include \"x\" . }}\n  a: 2\n",
        "- a: 1\n  c: {{ .y | nindent 0 }}\n  a: 2\n",
        "a: {{ .x -}}\nb: 1\nb: 2\n",
        "a: {{ .x }}\nb: 1\nc: {{ .y -}}\nb: 2\n",
        "- a: {{ .x }}\n- a: {{ .y }}\n",
        "{{ define \"x\" }}\na: 1\n{{ end }}\na: {{ .x }}\n",
        "l:\n{{ range .x }}\n- b: 1\n{{ if . }}\n  a: 1\n{{ continue }}\n{{ end }}\n  a: 2\n{{ end }}\n",
        "l:\n  a: 1\n{{ \"b:\" | indent 2 | trim }}\n  a: 2\n",
        "kind: {{ .x }}\n{{ if .y }}{{ include \"x.mark\" . }}{{ end }}\nkind: B\n",
        "kind: {{ .x }}\n{{/* next */}}{{ include \"x.mark\" . }}\nkind: B\n",
        "kind: {{ .x }}\n{{- include \"x.service\" . | nindent 0 }}\nkind: B\n",
        "l:\n- a: 1\n{{- include \"x\" (.y | nindent 4) }}\n  a: 2\n",
        "l:\n{% for x in l %}\n  - b: {{ x }}\n  {% if y %}\n    a: 1{% continue %}\n\n  {% endif %}\n    a: 2\n{% endfor %}\n",
        "a:\n{{ printf \"%s: |\" .x | indent 2 }}\n    b: 1\n    b: 2\n",
        "a: {{ x }}\nb: 1  #[linux]\nb: 2  # needs cmd [win]\n",
        "{% if a %}\nb: x\nc: {{ block_dir }}/d\n{% else %}\nb: y\n{% endif %}\n",
        "{{ define \"x\" }}\na: 1\na: 2\n{{ end }}\n",
        "a: {{ .x -}}\nb: 1\nc: {{ .y -}}\nb: 2\n",
        "{{ .x }}: 1\n{{ .x }}: 2\n",
        "a: {{ x }}\n{% if y %}\n{% endif %}\nb: 1  # [linux]\nb: 2\nc: 1\nc: 2  # [win]\n",
        "a: {{ .x }}\nb: 1\n# confq: ignore duplicate-key\nb: 2\n",
    ] {
        assert_eq!(doubles(right), [], "{right}");
    }
}

#[test]
fn many_values_on_one_line_of_a_template_take_no_longer_than_on_many() {
    let start = std::time::Instant::now();
    let many = |text: &str| text.repeat(60_000);
    for text in [
        format!("a: {{{}z: 1}}", many("k: 1, ")),
        format!("a: [{}1]", many("yes, ")),
        format!("a: {}\nb: 1\nb: 2", many("{{ .y }}")),
        many("k: 1\rb: yes\r"),
    ] {
        lint(format!("{{{{ if .x }}}}\n{text}\n{{{{ end }}}}\n").as_bytes(), &[]).unwrap();
    }
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn a_likely_mistake_can_be_allowed_and_a_wrong_name_does_not_stop() {
    let text = "{{- if .x }}\na: 1\nb 2\nc: 3\n{{- end }}\n";
    let likely = |text: &str, ignored: &[Rule]| lint(text.as_bytes(), ignored).unwrap().likely.is_some();
    assert!(likely(text, &[Rule::BooleanWord]));
    assert!(!likely(text, &[Rule::Syntax]));
    assert!(!likely(&text.replace("b 2", "# confq: ignore syntax\nb 2"), &[]));
    assert!(!likely(&format!("# confq: ignore file syntax\n{text}"), &[]));
    assert!(likely(&format!("# confq: ignore file nothing\n{text}"), &[]));
    // a wrong name gets a note and does not hide the other comments
    let text = "a: {{ .x }}\nb: no # confq: ignore boolean-word\nc: 1 # confq: ignore bolean-word\n";
    let report = lint(text.as_bytes(), &[]).unwrap();
    assert!(report.values.is_empty() && report.notes.len() == 1, "{report:?}");
    assert_eq!(report.notes[0].place.unwrap().line, 3);
    assert!(
        report.notes[0].message.ends_with("did you mean boolean-word"),
        "{:?}",
        report.notes
    );
    // the other names in the same comment count too, but not beside a mistake that they could hide
    let text = "a: {{ .x }}\nb: no # confq: ignore boolean-word, nothing\n";
    let report = lint(text.as_bytes(), &[]).unwrap();
    assert!(report.values.is_empty() && report.notes.len() == 1, "{report:?}");
    assert!(likely(
        "# confq: ignore file syntax, nothing\n{{- if .x }}\na: 1\nb 2\n{{- end }}\n",
        &[]
    ));
    assert!(!likely(
        "# confq: ignore nothing\n{{- if .x }}\na: 1\n{{- end }}\n",
        &[]
    ));
}

#[test]
fn comments_allow_a_rule() {
    expect(&[
        ("a: no # confq: ignore boolean-word\nb: no\n", &["2:4 boolean-word"]),
        ("# confq: ignore boolean-word\na: no\nb: no\n", &["3:4 boolean-word"]),
        // the name before version 1.4
        ("a: no # ymlio: ignore boolean-word\nb: no\n", &["2:4 boolean-word"]),
        (
            "# ymlio: ignore file lost-zero\na: [no, 1.10] # confq: ignore boolean-word\n",
            &[],
        ),
        ("a: 1\na: 2 #ymlio:ignore duplicate-key # why\n", &[]),
        (
            "x:\n  # confq: ignore boolean-word\n  # this is for Ansible\n  a: no\n  b: no\n",
            &["5:6 boolean-word"],
        ),
        ("# confq: ignore boolean-word\n\na: no\n", &["3:4 boolean-word"]),
        ("# confq: ignore boolean-word\n\n# more\na: no\n", &["4:4 boolean-word"]),
        ("a: 1 # confq: ignore boolean-word\nb: no\n", &["2:4 boolean-word"]),
        ("a: [no, 1.10] # confq: ignore lost-zero\n", &["1:5 boolean-word"]),
        (
            "a: [no, 1.10, 010] # confq: ignore lost-zero, boolean-word leading-zero\n",
            &[],
        ),
        (
            "# confq: ignore lost-zero\n# confq: ignore boolean-word\na: [no, 1.10]\n",
            &[],
        ),
        ("a: no # yamllint disable-line # confq: ignore boolean-word\n", &[]),
        ("a: no #confq:ignore boolean-word # Ansible wants it\n", &[]),
        ("a: 1\n...\n\u{feff}# confq: ignore boolean-word\nb: no\n", &[]),
        (
            "a: no\nb: 1.10\n---\nc: no\n# confq: ignore file boolean-word\n",
            &["2:4 lost-zero"],
        ),
        ("a: 1\na: 2 # confq: ignore duplicate-key\n", &[]),
        (
            "a: [\n  no, # confq: ignore boolean-word\n  no]\n",
            &["3:3 boolean-word"],
        ),
        (
            "t: |\n  # confq: ignore file boolean-word\n  # confq: ignore nonsense\na: no\n",
            &["4:4 boolean-word"],
        ),
        (
            "t: \"x # confq: ignore file boolean-word\"\na: 'x\n  # confq: ignore file boolean-word'\nb: no\n",
            &["4:4 boolean-word"],
        ),
        ("a: no\nt: x#confq:ignore file boolean-word\n", &["1:4 boolean-word"]),
        (
            "a: no # confq: ignored boolean-word\nb: no # see confq: ignore boolean-word\n",
            &["1:4 boolean-word", "2:4 boolean-word"],
        ),
        (
            "# confq: ignore boolean-word\r\na: no\r\nb: no # confq: ignore boolean-word\r\n",
            &[],
        ),
        ("a: *x # confq: ignore unknown-alias\nb: no\n", &["2:4 boolean-word"]),
        (
            "a: no # confq: ignore boolean-word\nb: no\n---\nb: c: d\n",
            &["2:4 boolean-word", "4:5 syntax"],
        ),
        (
            "# confq: ignore boolean-word\na: no # beside\nb: no\n",
            &["3:4 boolean-word"],
        ),
        ("a: 1 # confq: ignore nonsense\n---\nb: c: d\n", &["3:5 syntax"]),
        // a broken file may not pass because of a wrong name
        ("# confq: ignore syntax, nonsense\na: @x\n", &["2:4 syntax"]),
        (
            "a: no # confq: ignore boolean-word, nonsense\nb: @x\n",
            &["1:4 boolean-word", "2:4 syntax"],
        ),
    ]);
    let ignored = [Rule::BooleanWord, Rule::LeadingZero];
    let found = lint(b"a: no\nb: 1.10\nc: 010\n", &ignored).unwrap().findings;
    assert_eq!(places(&found), ["2:4 lost-zero"]);
}

#[test]
fn a_wrong_name_in_an_exception_is_an_error() {
    for (text, message, hint) in [
        (
            "a: 1\nb: 2 # ymlio: ignore booleanword\n",
            "line 2, column 6: there is no rule \"booleanword\", the rules are boolean-word, lost-zero,",
            "did you mean boolean-word",
        ),
        (
            "# confq: ignore\na: 1\n",
            "line 1, column 1: the name of a rule is missing after ignore",
            "",
        ),
        (
            "\n# confq: ignore file\na: 1\n",
            "line 2, column 1: the name of a rule is missing",
            "",
        ),
        (
            "# confq: ignore boolean-word because\na: 1\n",
            "there is no rule \"because\"",
            "",
        ),
        (
            "# confq: ignore lost-zero, one, two\na: 1\n",
            "there is no rule \"one\"",
            "",
        ),
    ] {
        let problem = lint(text.as_bytes(), &[]).unwrap_err();
        assert!(problem.to_string().contains(message), "{problem}");
        assert!(hint.is_empty() || problem.hint == hint, "{}", problem.hint);
    }
}

#[test]
fn every_rule_has_a_name_and_finds_something() {
    let text = "a: [no, 1.10, 010, 12:30:00, *x, \"a\u{200b}b\", 1e3, 12345678901234567891]\na: 1\nc: #fff\n";
    let mut rules: Vec<_> = findings(text).iter().map(|finding| finding.rule).collect();
    rules.extend(findings("a: b: c\n").iter().map(|finding| finding.rule));
    rules.extend(findings("a: {{ b }}\n").iter().map(|finding| finding.rule));
    let in_json = lint_as(b"[1,] // c", Json::Plain, &[]).unwrap().findings;
    rules.extend(in_json.iter().map(|finding| finding.rule));
    rules.extend(findings("- a\n  - b\n").iter().map(|finding| finding.rule));
    for rule in Rule::ALL {
        assert!(rules.contains(&rule), "{rule} was not found");
        assert_eq!(rule.name().parse::<Rule>().unwrap(), rule);
        assert!(!rule.summary().is_empty() && rule.explanation().ends_with('.'));
    }
}

#[test]
fn long_names_are_cut() {
    let key = "ü".repeat(100);
    let found = findings(&format!("{key}: 1\n{key}: 2\n"));
    assert!(found[0].message.contains("ü…") && found[0].message.chars().count() < 160);
}

#[test]
fn aliases_that_explode_are_visited_once() {
    let mut text = String::from("a0: &a0 [no]\n");
    for level in 1..=40 {
        text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}, *a{0}]\n", level - 1));
    }
    assert_eq!(places(&findings(&text)), ["1:10 boolean-word"]);
}

#[test]
fn one_very_long_line_takes_no_longer_than_many_short_ones() {
    let start = std::time::Instant::now();
    assert_eq!(findings(&format!("[{}]", "no, ".repeat(100_000))).len(), 100_000);
    assert_eq!(findings(&format!("[{}]", "1.10, ".repeat(100_000))).len(), 100_000);
    assert_eq!(findings(&"- a: 1.10\n".repeat(100_000)).len(), 100_000);
    assert_eq!(
        findings(&format!("a: [{}]\n", "x\u{200b}, ".repeat(100_000))).len(),
        100_000
    );
    assert_eq!(findings(&format!("a: {}\n", "x\u{200b}".repeat(100_000))).len(), 1);
    assert_eq!(
        findings(&format!("{}a: no\n", "# confq: ignore lost-zero\n".repeat(100_000))).len(),
        1
    );
    assert!(start.elapsed().as_secs() < 20);
}

fn files(text: &str, name: &str) -> Vec<Checked> {
    let mut findings = findings(text);
    for format in Format::ALL {
        format.mark_lines(text, &mut findings);
    }
    vec![Checked {
        name: name.into(),
        findings,
        likely: None,
        values: Vec::new(),
        details: Vec::new(),
    }]
}

#[test]
fn findings_are_written_for_people_and_for_programs() {
    let checked = files("a: 1.10\nb: *x\n", "a,b%.yml");
    assert_eq!(
        Format::Text.write(&checked),
        "a,b%.yml:1:4: This is read as a number, so 1.10 becomes 1.1. Write \"1.10\" in quotes if it is a version or a \
         name. (lost-zero)\na,b%.yml:2:4: There is no anchor &x above *x in this document, so the file cannot be read. \
         Put &x in front of the value to repeat, or write '*x' in quotes if it is a text. (unknown-alias)\n"
    );
    let lines = Format::GitHub.write(&checked);
    let lines: Vec<_> = lines.lines().collect();
    assert!(lines[0].starts_with("::warning file=a%2Cb%25.yml,line=1,col=4,title=lost-zero::This is read"));
    assert!(lines[1].starts_with("::error file=a%2Cb%25.yml,line=2,col=4,title=unknown-alias::There is"));
    assert_eq!(
        Format::Json.write(&files("a: 007\n", "x.yml")),
        "[\n  {\n    \"file\": \"x.yml\",\n    \"line\": 1,\n    \"column\": 4,\n    \"rule\": \"leading-zero\",\n    \
         \"message\": \"This is read as a number, so it loses the zero at the start.\",\n    \"fix\": \"Write it in quotes if it \
         is a text, or without the zero if it is a number.\"\n  }\n]\n"
    );
    let nothing = files("a: 1\n", "x.yml");
    assert_eq!(Format::Json.write(&nothing), "[]\n");
    assert_eq!(Format::Text.write(&nothing) + &Format::GitHub.write(&nothing), "");
    assert!(Format::Sarif.write(&nothing).contains("\"results\": []"));
    assert_eq!("sarif".parse::<Format>().unwrap(), Format::Sarif);
    let problem = "xml".parse::<Format>().unwrap_err();
    assert_eq!(
        problem.message,
        "the format is text, json, github, gitlab or sarif, not \"xml\""
    );
}

#[test]
fn gitlab_shows_a_finding_as_old_if_only_lines_above_or_below_it_change() {
    let fingerprints = |text: &str| -> Vec<String> {
        let report = Format::GitLab.write(&files(text, "a.yml"));
        let found = report.split("\"fingerprint\": \"").skip(1);
        found.map(|rest| rest.split('"').next().unwrap().to_string()).collect()
    };
    let old = fingerprints("a: no\nl: [yes, on]\nb: 1.10\n");
    assert_eq!(old.len(), 4);
    assert_eq!(fingerprints("# x\nc: 1\n\na: no\nl: [yes, on]\nb: 1.10\nd: 2\n"), old);
    // only the changed line has a new finding
    let changed = fingerprints("a: off\nl: [yes, on]\nb: 1.10\n");
    assert!(changed[0] != old[0] && changed[1..] == old[1..]);
    let report = Format::GitLab.write(&files("a: 1.10\nb: *x\n", "./k/a.yml"));
    for part in [
        "\"description\": \"This is read as a number, so 1.10 becomes 1.1. Write \\\"1.10\\\" in quotes if it is a version or a \
         name. (lost-zero)\",\n    \"check_name\": \"lost-zero\"",
        "\"severity\": \"minor\",\n    \"location\": {\"path\": \"k/a.yml\", \"lines\": {\"begin\": 1}}",
        "\"severity\": \"major\",\n    \"location\": {\"path\": \"k/a.yml\", \"lines\": {\"begin\": 2}}",
    ] {
        assert!(report.contains(part), "{part} is missing in {report}");
    }
    assert_eq!(Format::GitLab.write(&files("a: 1\n", "a.yml")), "[]\n");
}

#[test]
fn sarif_has_places_levels_and_addresses() {
    let sarif = Format::Sarif.write(&files("a: 1.10\nb: *x\n", "sub folder/ü.yml"));
    assert!(!sarif.contains("invocations"), "{sarif}");
    for part in [
        "\"version\": \"2.1.0\"",
        "\"columnKind\": \"unicodeCodePoints\"",
        "{\"ruleId\": \"lost-zero\", \"ruleIndex\": 1, \"level\": \"warning\"",
        "{\"ruleId\": \"unknown-alias\", \"ruleIndex\": 8, \"level\": \"error\"",
        "{\"uri\": \"sub%20folder/%C3%BC.yml\"}, \"region\": {\"startLine\": 1, \"startColumn\": 4, \"endLine\": 1, \
         \"endColumn\": 8}",
    ] {
        assert!(sarif.contains(part), "{part} is missing in {sarif}");
    }
    let double = Format::Sarif.write(&files("a: 1\na: 2\n", "a.yml"));
    assert!(double.contains("or write two << as one with a list"), "{double}");
    let sarif = Format::Sarif.write(&files("'[x](http://y)': 1\n'[x](http://y)': 2\n", "a.yml"));
    assert!(
        sarif.contains("[x] (http://y)") && !sarif.contains("]("),
        "a key must not become a link"
    );
    for (name, uri) in [
        ("/tmp/a.yml", "file:///tmp/a.yml"),
        ("C:/a b.yml", "file:///C:/a%20b.yml"),
        ("a:b.yml", "./a:b.yml"),
        ("conf/a:b#?.yml", "conf/a:b%23%3F.yml"),
    ] {
        let sarif = Format::Sarif.write(&files("a: 007\n", name));
        assert!(sarif.contains(&format!("{{\"uri\": \"{uri}\"}}")), "{name}");
    }
}

/// A different hash makes code scanning report old findings as new.
#[test]
fn a_finding_is_known_again_after_lines_were_added_above_it() {
    let hash = |text: &str| files(text, "a.yml")[0].findings.last().unwrap().line_hash.clone();
    let lines = "b: 1.10\nc: some text that fills the lines below it\nd: so that the number covers all of them and not the end\n";
    let before = hash(lines);
    assert!(before.ends_with(":1") && before.len() > 10, "{before}");
    assert_eq!(hash(&format!("# new\na: 1\n{lines}")), before);
    assert_eq!(hash(&lines.replace('\n', "\r\n")), before);
    assert_ne!(hash(&lines.replace("1.10", "1.20")), before);
    let sarif = Format::Sarif.write(&files(lines, "a.yml"));
    assert!(sarif.contains(&format!(
        "\"partialFingerprints\": {{\"primaryLocationLineHash\": \"{before}\"}}"
    )));
}

/// They take longer than the rest, and an editor asks after each key.
#[test]
fn only_the_formats_that_print_line_marks_make_them() {
    for format in Format::ALL {
        let mut findings = findings("a: 1\nb: 1.10\n");
        format.mark_lines("a: 1\nb: 1.10\n", &mut findings);
        let (has_hash, has_key) = (!findings[0].line_hash.is_empty(), findings[0].line_key != 0);
        let expected = (format == Format::Sarif, format == Format::GitLab);
        assert_eq!((has_hash, has_key), expected, "{format:?}");
    }
}

#[test]
fn nothing_dangerous_reaches_a_terminal() {
    let checked = files("\"\\e[31m\\u202e\\n\": 1\n\"\\e[31m\\u202e\\n\": 2\n", "\x1b[31m\n.yml");
    for format in Format::ALL {
        let text = format.write(&checked);
        assert!(!text.contains(['\x1b', '\u{202e}']), "{text}");
    }
    assert_eq!(Format::Text.write(&checked).lines().count(), 1);
    assert_eq!(Format::GitHub.write(&checked).lines().count(), 1);
}

#[test]
fn an_item_in_the_text_of_the_one_above_is_found() {
    expect(&[
        ("env:\n  - A=1\n   - B=2\n   - C=3\n  - D=4\n", &["3:4 list-in-text"]),
        (
            "env:\n- a\n  - b\n- c\n  - d\n",
            &["3:3 list-in-text", "5:3 list-in-text"],
        ),
        ("- a\n\n  - b\n", &["3:3 list-in-text"]),
        ("- - a\n    - b\n", &["2:5 list-in-text"]),
        ("-\n  a\n - b\n", &["3:2 list-in-text"]),
        ("- a\n   -\n", &["2:4 list-in-text"]),
        ("- a\n   -", &["2:4 list-in-text"]),
        ("- a\n   - # c\n", &["2:4 list-in-text"]),
        ("- a\n   -\n  b\n", &["2:4 list-in-text"]),
        ("- a\n   -\tb\n", &["2:4 list-in-text"]),
        ("- a\n \t- b\n", &["2:3 list-in-text"]),
        ("- a\r\n   -\r\n  b\r\n", &["2:4 list-in-text"]),
        ("- !!str a\n   - b\n", &["2:4 list-in-text"]),
        ("- &x a\n   - b\n", &["2:4 list-in-text"]),
        ("- &x !t\n  a\n   - b\n", &["3:4 list-in-text"]),
        (
            "- a\n  -b\n  --- c\n  -- d\n- c - d\n- e\n  - \n",
            &["7:3 list-in-text"],
        ),
        ("- a\n  -b\n  --- c\n  -- d -\n- c - d\n- e -\n-\n", &[]),
        (
            "- \"a\n  - b\"\n- !!str 'a\n  -\n  b'\n- |\n  a\n  - b\n- [a\n  - b]\n",
            &[],
        ),
        (
            "expr: a\n  - b\nlist:\n  - x: a\n      - b\n  - ? a\n      - b\n    : c\n",
            &[],
        ),
        ("a\n- b\n", &[]),
    ]);
    let finding = findings("-\n  secret\n - hidden\n").remove(0);
    assert_eq!(
        (finding.message.as_str(), finding.fix.as_str()),
        (
            "This is no new item, it is a part of the text on line 2, because its dash is deeper than the one above.",
            "Put the dash in the column of the one above, or write the text in quotes."
        )
    );
    assert_eq!((finding.end.line, finding.end.column), (3, 3));
}

#[test]
fn a_comment_at_the_start_of_an_item_allows_a_list_in_its_text() {
    const NAME: &str = "# confq: ignore list-in-text";
    for allowed in [
        "NAME\n- a\n  - b\n  - c\n",
        "NAME\r\n# because\r\n- a\r\n\r\n  - b\r\n",
        "- NAME\n  a\n  c\n  - b\n",
        "- &x NAME\n  !!str\n  a\n  - b\n",
        "-\n  NAME\n  a\n  - b\n",
        "x:\n  NAME\n  - - a\n      - b\n",
        "- a\n  - b NAME\n",
        "# confq: ignore file list-in-text\n- a\n  - b\n",
    ] {
        let text = allowed.replace("NAME", NAME);
        assert_eq!(places(&findings(&text)), [""; 0], "{text:?}");
    }
    for (text, expected) in [
        ("- a NAME\n- a\n  - b\n", "3:3 list-in-text"),
        ("NAME\n- a\n- a\n  - b\n", "4:3 list-in-text"),
        ("NAME\n\n- a\n  - b\n", "4:3 list-in-text"),
        ("- a\n  - b\n- c NAME\n", "2:3 list-in-text"),
        ("NAME\n- - a\n    - b\n  - c\n    - d\n", "5:5 list-in-text"),
        (
            "# confq: ignore invisible-character\n- a\n  - \u{200b}b\n",
            "3:3 list-in-text",
        ),
    ] {
        let text = text.replace("NAME", NAME);
        assert_eq!(places(&findings(&text))[0], expected, "{text:?}");
    }
}

#[test]
fn a_comment_at_the_first_line_of_a_text_allows_what_is_in_it() {
    const NAME: &str = "# confq: ignore invisible-character";
    for allowed in [
        "a: | NAME\n  x\n\n  y\u{200b}\n",
        "NAME\na: >-\n  x\n  y\u{200b}\n",
        "NAME\n- 'x\n\n  y\u{200b}'\n",
        "a:\r\n  NAME\r\n  x\r\n  y\u{200b}\r\n",
        "# confq: ignore invisible-character, list-in-text\n- a\n  - \u{200b}b\n",
    ] {
        let text = allowed.replace("NAME", NAME);
        assert_eq!(places(&findings(&text)), [""; 0], "{text:?}");
    }
    for (text, expected) in [
        // it is only about the first of the two texts
        ("a: | NAME\n  x\nb: |\n  y\u{200b}\n", "4:4 invisible-character"),
        ("a: NAME\n  x\n  y\u{200b}\n", "3:4 invisible-character"),
        // a list has lines of its own
        ("NAME\na: [x,\n  y\u{200b}]\n", "3:4 invisible-character"),
        (
            "a: | # confq: ignore lost-zero\n  y\u{200b}\n",
            "2:4 invisible-character",
        ),
    ] {
        let text = text.replace("NAME", NAME);
        assert_eq!(places(&findings(&text)), [expected], "{text:?}");
    }
}
