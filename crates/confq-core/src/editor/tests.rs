use super::*;
use crate::{parse, parse_as};

fn set_with(text: &str, path: &str, value: &str, options: SetOptions) -> Result<Changed> {
    let tree = parse(text).valid().unwrap();
    let mut editor = Editor::new(&tree)?;
    editor.set(0, &path.parse()?, value, options)?;
    editor.finish()
}

fn set(text: &str, path: &str, value: &str, read_as: ReadAs) -> String {
    let options = SetOptions {
        read_as,
        creates_path: false,
    };
    set_with(text, path, value, options).map_or_else(|problem| problem.to_string(), |changed| changed.text)
}

#[test]
fn values_are_changed_and_nothing_else() {
    for (name, text, path, value, expected) in [
        (
            "number",
            "a: 1\nb:   2 # two\nc: 3\n",
            "b",
            "22",
            "a: 1\nb:   22 # two\nc: 3\n",
        ),
        (
            "deep",
            "a:\n  - x: 1\n    y: 2\n",
            "a[0].y",
            "3",
            "a:\n  - x: 1\n    y: 3\n",
        ),
        ("keeps single quotes", "a: 'x' # c\n", "a", "it's", "a: 'it''s' # c\n"),
        ("keeps double quotes", "a: \"x\"\n", "a", "y z", "a: \"y z\"\n"),
        ("empty value", "a: # c\nb: 1\n", "a", "5", "a: 5 # c\nb: 1\n"),
        (
            "blanks before the comment of a text",
            "a: |   # c\n  x\n",
            "a",
            "|-\n  x\n  y",
            "a: |-   # c\n  x\n  y\n",
        ),
        ("a text in one line", "a: |   # c\n  x\n", "a", "y", "a: y   # c\n"),
        (
            "a whole document in one line",
            "|   # c\n  x\n",
            "",
            "y z",
            "y z   # c\n",
        ),
        (
            "blanks at the end of the first line",
            "a: >  \n  x\n",
            "a",
            "|-\n  x\n  y",
            "a: |-  \n  x\n  y\n",
        ),
        (
            "a blank line above the value",
            "a:\n\n  1\nb: 2\n",
            "a",
            "3",
            "a:\n\n  3\nb: 2\n",
        ),
        (
            "a blank line above a value further in",
            "a:\n\n      1 # c\nb: 2\n",
            "a",
            "3",
            "a:\n\n      3 # c\nb: 2\n",
        ),
        (
            "a blank line above a map",
            "-\n\n  a: 1\n",
            "[0]",
            "b: 2",
            "-\n\n  b: 2\n",
        ),
        (
            "a blank line below an anchor",
            "a: &x\n\n  1\n",
            "a",
            "3",
            "a: &x\n\n  3\n",
        ),
        ("blanks behind an anchor", "a: &x   1\n", "a", "2", "a: &x   2\n"),
        ("blanks in a list", "[&x   1, 2]\n", "[0]", "3", "[&x   3, 2]\n"),
        ("lines at the end", "a: 1", "a", "|\n  x\n", "a: |\n  x\n"),
        (
            "a file with a byte order mark",
            "a: &x 1\n",
            "a",
            "\u{FEFF}b: 2\n",
            "a: &x\n  b: 2\n",
        ),
        (
            "lines that end without a break",
            "a: 1\nb: 2\n",
            "a",
            "|\n  x",
            "a: |-\n  x\nb: 2\n",
        ),
        (
            "kept lines before blank lines",
            "a: 1\n\n\nb: 2\n",
            "a",
            "|+\n  x\n",
            "a: |\n  x\n\n\nb: 2\n",
        ),
        (
            "two kept lines before blank lines",
            "a: 1\n\n\nb: 2\n",
            "a",
            "|+\n  x\n\n",
            "a: \"x\\n\\n\"\n\n\nb: 2\n",
        ),
        (
            "kept lines before a key",
            "a: 1\nb: 2\n",
            "a",
            "|+\n  x\n\n\n",
            "a: |+\n  x\n\n\nb: 2\n",
        ),
        (
            "text with a comma inside braces",
            "a: {b: 1}\n",
            "a.b",
            "x, y",
            "a: {b: \"x, y\"}\n",
        ),
        (
            "lines inside braces",
            "a: {b: 1}\n",
            "a.b",
            "|\n  x\n",
            "a: {b: \"x\\n\"}\n",
        ),
        (
            "map inside braces",
            "a: {b: 1}\n",
            "a.b",
            "x: 1\ny:\n- 2\n",
            "a: {b: {x: 1, y: [2]}}\n",
        ),
        ("anchor stays", "a: &x 1\nb: *x\n", "a", "2", "a: &x 2\nb: *x\n"),
        ("in place of an alias", "a: &x 1\nb: *x\n", "b", "2", "a: &x 1\nb: 2\n"),
        ("an alias", "a: &x 1\nb: 2\n", "b", "*x", "a: &x 1\nb: *x\n"),
        (
            "windows line endings",
            "a: 1\r\nb: 2\r\n",
            "a",
            "x: 1\ny: 2\n",
            "a:\r\n  x: 1\r\n  y: 2\r\nb: 2\r\n",
        ),
        ("no line break at the end", "a: 1\nb: 2", "b", "3", "a: 1\nb: 3"),
        ("whole document", "# c\na: 1\n# d\n", "", "[1]", "# c\n[1]\n# d\n"),
        (
            "big number",
            "a: 1\n",
            "a",
            "12345678901234567890123",
            "a: 12345678901234567890123\n",
        ),
        ("key with a dot", "a.b:\n  c: 1\n", "\"a.b\".c", "2", "a.b:\n  c: 2\n"),
        ("json pointer", "a/b:\n  - 1\n", "/a~1b/0", "2", "a/b:\n  - 2\n"),
        (
            "missing key",
            "a: 1\n",
            "a.b",
            "1",
            "line 1, column 4: there is nothing at a.b: this is a single value, not a map",
        ),
        ("nothing", "a: 1\n", "a", " ", "the new value is empty"),
        (
            "only a comment",
            "a: 1\n",
            "a",
            "# c",
            "the new value is only a comment",
        ),
        (
            "through an alias",
            "a: &a\n  x: 1\nb: *a\n",
            "b.x",
            "2",
            "line 3, column 4: b.x comes from the alias on line 3, change it at the anchor &a on line 1",
        ),
        (
            "comment inside braces",
            "a: {b: 1}\n",
            "a.b",
            "2 # c",
            "a.b cannot be set: a comment cannot be written around a value inside { } or [ ]",
        ),
        (
            "comment in a new entry of a JSON file",
            "{\"a\": 1}\n",
            "b",
            "2 # c",
            "b cannot be added: a comment cannot be written around a value inside { } or [ ]",
        ),
    ] {
        assert_eq!(set(text, path, value, ReadAs::Yaml), expected, "{name}");
    }
    for (text, path, value, expected) in [
        ("a:\n  x: &x 1\nb: *x\n", "a", "2", "line 3 uses the anchor &x"),
        (
            "a:\n  x: &x1 1\nb: *x1\n",
            "a",
            "2",
            "line 3 uses the anchor &..., keep it in the new value",
        ),
        (
            "a: &x\n  b: &x 1\nc: *x\n",
            "a",
            "2",
            "the alias *x would get another value",
        ),
        (
            "a:\n  b: &x 1\nc: *x\n",
            "a",
            "{b: &x 2}",
            "the alias *x would get another value",
        ),
        (
            "a: 1\nb: &x 2\nc:\n  d: 3\ne: *x\n",
            "c.d",
            "&x 4",
            "the alias *x would get another value",
        ),
        // only as a text in quotes, the comment below would stay one
        (
            "a:\n    b: &x 1\n  # c\nb: *x\n",
            "a",
            "|\n  t\n",
            "line 4 uses the anchor &x, keep it in the new value",
        ),
        ("a: 1\n", "a", "*x", "*x"),
        ("a: 1\n", "a", "1\n---\n2", "more than one document"),
        ("a: 1\n", "a", "x: y: z", "the new value: "),
    ] {
        let found = set(text, path, value, ReadAs::Yaml);
        assert!(
            found.contains(expected) && found != text,
            "{text:?} {path} {value:?}: {found}"
        );
    }
}

#[test]
fn braces_get_quotes_where_lint_would_report_them() {
    use ReadAs::{LikeBefore, Text, Yaml};
    let reports = |text: &str| {
        let report = crate::lint::lint(text.as_bytes(), &[]).unwrap();
        let mut findings = report.findings.iter();
        findings.any(|finding| finding.rule == crate::lint::Rule::TemplateBraces)
    };
    for (text, path, value, expected) in [
        ("a: true # c\n", "a", "{{ x }}", "a: \"{{ x }}\" # c\n"),
        ("a:\nb: 1\n", "a", "{{ x }}", "a: \"{{ x }}\"\nb: 1\n"),
        ("a: 1\n", "b", "{{ x }}", "a: 1\nb: \"{{ x }}\"\n"),
        ("a: [1]\n", "a[+]", "{{ x }}", "a: [1, \"{{ x }}\"]\n"),
        ("a: 1\n", "a", "{{ x }} # c", "a: \"{{ x }}\" # c\n"),
        (
            "a: 1\n",
            "a",
            "[{{ x }}, {b: {{ y }}}]",
            "a: [\"{{ x }}\", {b: \"{{ y }}\"}]\n",
        ),
        (
            "a: 1\n",
            "a",
            "{{ x | default('b') }}",
            "a: \"{{ x | default('b') }}\"\n",
        ),
        ("{\"a\": 1}\n", "a", "{{ x }}", "{\"a\": \"{{ x }}\"}\n"),
        ("a: {{ y }}\nb: 1\n", "b", "{{ x }}", "a: {{ y }}\nb: \"{{ x }}\"\n"),
    ] {
        assert_eq!(set(text, path, value, LikeBefore), expected, "{text:?}");
        assert!(reports(&set(text, path, value, Yaml)), "{text:?}");
        assert_eq!(reports(expected), reports(text), "{text:?}");
    }
    let options = SetOptions::default();
    let notes = set_with("a: 1\n", "a", "{{ x }}", options).unwrap().notes;
    assert_eq!(
        notes[0].to_string(),
        "line 1, column 4: {{ x }} gets quotes, because many programs refuse the file without them"
    );
    assert_eq!((notes.len(), notes[0].advice), (1, Some(Advice::LeaveQuotesOut)));
    // an action of Helm makes the file a template
    for (text, value, expected) in [
        ("a: 1\nb: {{ .y }}\n", "{{ x }}", "a: {{ x }}\nb: {{ .y }}\n"),
        ("a: 1\n", "{{ .x }}", "a: {{ .x }}\n"),
        ("a: 1\n", "[{{ .x }}, {{ y }}]", "a: [{{ .x }}, {{ y }}]\n"),
        ("a: {}\n", "{{ toYaml .Values.a }}", "a: {{ toYaml .Values.a }}\n"),
        ("a: 1\nb: {{ int .y }}\n", "{{ x }}", "a: {{ x }}\nb: {{ int .y }}\n"),
        ("a: 1\nb: \"{{ .y }}\"\n", "{{ x }}", "a: {{ x }}\nb: \"{{ .y }}\"\n"),
        ("# {{ .y }}\na: 1\n", "{{ x }}", "# {{ .y }}\na: {{ x }}\n"),
    ] {
        let changed = set_with(text, "a", value, options).unwrap();
        assert_eq!((changed.text.as_str(), changed.notes.len()), (expected, 0));
    }
    assert_eq!(set("a: 1\n", "a", "{{ x }}", Text), "a: \"{{ x }}\"\n");
}

#[test]
fn a_new_text_in_kyaml_gets_double_quotes() {
    use ReadAs::{LikeBefore, Text, Yaml};
    for (text, path, value, read_as, expected) in [
        ("{a: \"x\",}\n", "c", "z", LikeBefore, "{a: \"x\", c: \"z\",}\n"),
        ("{a: \"x\",}\n", "c", "'z'", LikeBefore, "{a: \"x\", c: \"z\",}\n"),
        ("{a: \"x\",}\n", "c", "12", Text, "{a: \"x\", c: \"12\",}\n"),
        ("{a: \"x\",}\n", "a", "'z'", LikeBefore, "{a: \"z\",}\n"),
        ("{a: \"x\", n: 5,}\n", "n", "z", LikeBefore, "{a: \"x\", n: \"z\",}\n"),
        ("{a: \"x\", n: 5,}\n", "n", "z", Text, "{a: \"x\", n: \"z\",}\n"),
        (
            "{a: \"x\", n: {},}\n",
            "n.b",
            "z",
            LikeBefore,
            "{a: \"x\", n: {b: \"z\"},}\n",
        ),
        (
            "{a: \"x\", l: [\"y\"],}\n",
            "l[+]",
            "z",
            LikeBefore,
            "{a: \"x\", l: [\"y\", \"z\"],}\n",
        ),
        (
            "{\n  a: \"x\", # c\n}\n",
            "b",
            "z",
            LikeBefore,
            "{\n  a: \"x\", # c\n  b: \"z\",\n}\n",
        ),
        (
            "{a: \"x\",}\n",
            "c",
            "{b: 1, d: [e, no]}",
            Yaml,
            "{a: \"x\", c: {b: 1, d: [\"e\", no]},}\n",
        ),
        // a word that is no text for every program stays as it was typed, and the next call sees the same form
        ("{a: \"x\",}\n", "c", "no", LikeBefore, "{a: \"x\", c: no,}\n"),
        (
            "{a: \"x\", c: no,}\n",
            "d",
            "z",
            LikeBefore,
            "{a: \"x\", c: no, d: \"z\",}\n",
        ),
        (
            "{a: \"x\", c: 2026-12-24,}\n",
            "d",
            "z",
            LikeBefore,
            "{a: \"x\", c: 2026-12-24, d: \"z\",}\n",
        ),
        ("{a: \"x\",}\n", "c", "1.10", LikeBefore, "{a: \"x\", c: 1.10,}\n"),
        ("{a: \"x\",}\n", "c", "{{ name }}", Yaml, "{a: \"x\", c: {{ name }},}\n"),
        (
            "{a: \"x\", c: {{ name }},}\n",
            "d",
            "z",
            LikeBefore,
            "{a: \"x\", c: {{ name }}, d: \"z\",}\n",
        ),
        (
            "{a: \"x\", c: pre-{{ .Values.c }}, d: {},}\n",
            "d.e",
            "z",
            LikeBefore,
            "{a: \"x\", c: pre-{{ .Values.c }}, d: {e: \"z\"},}\n",
        ),
        ("{a: \"x\",}\n", "c", "!Ref z", LikeBefore, "{a: \"x\", c: !Ref z,}\n"),
        ("{a: \"x\", c: !t y,}\n", "c", "z", LikeBefore, "{a: \"x\", c: !t z,}\n"),
        (
            "{a: \"x\",}\n",
            "c",
            "[&x word, *x]",
            LikeBefore,
            "{a: \"x\", c: [&x \"word\", *x],}\n",
        ),
        ("{a: \"x\",}\n", "\"b c\"", "z", LikeBefore, "{a: \"x\", b c: \"z\",}\n"),
    ] {
        assert_eq!(
            set(text, path, value, read_as),
            expected,
            "{text:?} at {path} becomes {value:?}"
        );
    }
    let refused = set("{a: \"x\",}\n", "c", "z # c", ReadAs::LikeBefore);
    assert!(refused.contains("a comment"), "{refused}");
}

#[test]
fn a_new_map_in_kyaml_has_one_entry_per_line() {
    const TEXT: &str = "---\n{\n  a: \"x\",\n  m: {},\n  l: [{\n    b: \"y\", # c\n  }],\n  s: [\"z\", 1],\n}\n";
    for (path, value, old, new) in [
        ("m.b", "z", "  m: {},\n", "  m: {\n    b: \"z\",\n  },\n"),
        (
            "m.b.c",
            "[z, 1]",
            "  m: {},\n",
            "  m: {\n    b: {\n      c: [\n        \"z\",\n        1,\n      ],\n    },\n  },\n",
        ),
        (
            "m",
            "{b: {}, c: [], d: [{}]}",
            "  m: {},\n",
            "  m: {\n    b: {},\n    c: [],\n    d: [{}],\n  },\n",
        ),
        (
            "m",
            "[{b: 1}, {c: 2}]",
            "  m: {},\n",
            "  m: [{\n    b: 1,\n  }, {\n    c: 2,\n  }],\n",
        ),
        (
            "m",
            "[1, {c: 2}]",
            "  m: {},\n",
            "  m: [\n    1,\n    {\n      c: 2,\n    },\n  ],\n",
        ),
        ("a", "{b: z}", "  a: \"x\",\n", "  a: \"{b: z}\",\n"),
        ("l[+]", "{b: z}", "  }],\n", "  }, {\n    b: \"z\",\n  }],\n"),
        ("l[+]", "z", "  }],\n", "  }, \"z\"],\n"),
        (
            "l[0].d",
            "{e: z}",
            " # c\n",
            " # c\n    d: {\n      e: \"z\",\n    },\n",
        ),
        ("s[+]", "{b: z}", "1],", "1, {b: \"z\"}],"),
        ("s[1]", "{b: z}", "1],", "{b: \"z\"}],"),
        (
            "m",
            "b: 1\nc: [z]\n",
            "  m: {},\n",
            "  m: {\n    b: 1,\n    c: [\n      \"z\",\n    ],\n  },\n",
        ),
        (
            "m",
            "{b: {{ name }}}",
            "  m: {},\n",
            "  m: {\n    b: \"{{ name }}\",\n  },\n",
        ),
        ("m", "{[b]: z}", "{}", "{[b]: z}"),
    ] {
        let options = SetOptions {
            read_as: ReadAs::LikeBefore,
            creates_path: true,
        };
        // the same with wider indentation and with the line breaks of Windows
        for (step, newline) in [("  ", "\n"), ("    ", "\n"), ("  ", "\r\n")] {
            let form = |text: &str| text.replace("  ", step).replace('\n', newline);
            let changed = set_with(&form(TEXT), path, value, options);
            let expected = form(&TEXT.replacen(old, new, 1));
            assert_eq!(changed.unwrap().text, expected, "{path} becomes {value:?}");
        }
    }
    let on_one_line = "{a: \"x\", m: {},}\n";
    assert_eq!(
        set(on_one_line, "m", "{b: [z]}", ReadAs::Yaml),
        "{a: \"x\", m: {b: [\"z\"]},}\n"
    );
    let first_line = "{a: \"x\",\n m: {},}\n";
    assert_eq!(
        set(first_line, "m", "{b: 1}", ReadAs::Yaml),
        "{a: \"x\",\n m: {\n   b: 1,\n },}\n"
    );
    let with_comment = "{\n  a: \"x\",\n  m: { # c\n  },\n}\n";
    assert_eq!(
        set(with_comment, "m.b", "{d: 1}", ReadAs::Yaml),
        "{\n  a: \"x\",\n  m: { # c\n    b: {\n      d: 1,\n    },\n  },\n}\n"
    );
    let with_tabs = "{\n\ta: \"x\",\n\tm: {\n\t\tb: 1,\n\t},\n}\n";
    assert_eq!(
        set(with_tabs, "m.c", "{d: z}", ReadAs::Yaml),
        with_tabs.replace("b: 1,\n", "b: 1,\n\t\tc: {d: \"z\"},\n")
    );
    // other programs read such a key only after a question mark
    let long = "k".repeat(1100);
    let changed = set(TEXT, "m", &format!("{{? {long} : z}}"), ReadAs::Yaml);
    assert_eq!(
        changed,
        TEXT.replace("m: {}", &format!("m: {{\n    ? {long}: \"z\",\n  }}"))
    );
    let deep = format!("{}1{}", "{a: ".repeat(3000), "}".repeat(3000));
    let changed = set(TEXT, "m", &deep, ReadAs::Yaml);
    assert_eq!(changed, TEXT.replace("m: {}", &format!("m: {deep}")));
}

#[test]
fn only_kyaml_gets_double_quotes() {
    for (text, path, expected) in [
        ("command: [\"a\"]\n", "command[+]", "command: [\"a\", z]\n"),
        ("{a: \"x\"}\n", "c", "{a: \"x\", c: z}\n"),
        ("{a: \"x\", b: word,}\n", "c", "{a: \"x\", b: word, c: z,}\n"),
        ("{a: \"x\", b: 'y',}\n", "c", "{a: \"x\", b: 'y', c: z,}\n"),
        ("{a: 1,}\n", "c", "{a: 1, c: z,}\n"),
        ("[\"x\", \"y\"] # c\n", "[+]", "[\"x\", \"y\", z] # c\n"),
        ("{\"a\": \"b\"}\n", "c", "{\"a\": \"b\", \"c\": \"z\"}\n"),
        ("# c\n{\"a\": \"b\"}\n", "c", "# c\n{\"a\": \"b\", c: z}\n"),
        ("---\n{\"a\": \"b\"}\n", "c", "---\n{\"a\": \"b\", c: z}\n"),
        ("{\"a\": \"b\"}\n---\n1\n", "c", "{\"a\": \"b\", c: z}\n---\n1\n"),
    ] {
        assert_eq!(set(text, path, "z", ReadAs::LikeBefore), expected, "{text:?}");
    }
    let tree = parse("{a: \"x\",}\n---\n{a: x,}\n---\n{a: \"x\",}\n");
    let mut editor = Editor::new(&tree).unwrap();
    for document in 0..3 {
        let path = "b".parse().unwrap();
        editor.set(document, &path, "z", SetOptions::default()).unwrap();
    }
    assert_eq!(
        editor.finish().unwrap().text,
        "{a: \"x\", b: \"z\",}\n---\n{a: x, b: z,}\n---\n{a: \"x\", b: \"z\",}\n"
    );
}

#[test]
fn braces_without_a_place_for_quotes_are_written_as_before() {
    let options = SetOptions::default();
    for (text, path, expected) in [
        (
            "a: &a {b: 1}\nc:\n  <<: *a\n",
            "c.<<",
            "a: &a {b: 1}\nc:\n  <<: {{ x }}\n",
        ),
        ("a: &a {b: 1}\nc: {<<: *a}\n", "a", "a: &a {{ x }}\nc: {<<: *a}\n"),
        ("a: {b:[1], c: 2}\n", "a.b", "a: {b:{{ x }}, c: 2}\n"),
    ] {
        let changed = set_with(text, path, "{{ x }}", options).unwrap();
        assert_eq!(changed.text, expected);
        assert!(
            changed.notes.iter().all(|note| note.advice.is_none()),
            "{:?}",
            changed.notes
        );
    }
    // the other places still get quotes
    let text = "- a: {b:[1]}\n- a: {b: [1]}\n".repeat(6);
    let tree = parse(&text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let places: Vec<_> = (0..12)
        .map(|item| (0, format!("[{item}].a.b").parse().unwrap()))
        .collect();
    editor.set_in_documents(&places, "{{ x }}", options).unwrap();
    assert_eq!(
        editor.finish().unwrap().text,
        "- a: {b:{{ x }}}\n- a: {b: \"{{ x }}\"}\n".repeat(6)
    );
}

#[test]
fn a_text_stays_a_text() {
    use ReadAs::{LikeBefore, Text, Yaml};
    const MARK: &str = "the --- in front is left out, because YAML reads it as the start of a document";
    for (text, value, read_as, expected, note) in [
        (
            "a: \"3.9\"\n",
            "3.10",
            LikeBefore,
            "a: \"3.10\"\n",
            "the old value is a text, so 3.10 is written as a text too",
        ),
        (
            "a: 1.2.0\n",
            "1.10",
            LikeBefore,
            "a: \"1.10\"\n",
            "the old value is a text, so 1.10 is written as a text too",
        ),
        ("a: 1.2.0 # c\n", "1.3.0", LikeBefore, "a: 1.3.0 # c\n", ""),
        (
            "a: text\n",
            "no",
            LikeBefore,
            "a: \"no\"\n",
            "the old value is a text, so no is written as a text too",
        ),
        (
            "a: 'x'\n",
            "on",
            LikeBefore,
            "a: 'on'\n",
            "the old value is a text, so on is written as a text too",
        ),
        ("a: 'x'\n", "it's", LikeBefore, "a: 'it''s'\n", ""),
        (
            "{\"a\": \"x\"}\n",
            "'8080'",
            LikeBefore,
            "{\"a\": \"8080\"}\n",
            "the quotes of '8080' are read as YAML and are not part of the text",
        ),
        (
            "{\"a\": \"x\"}\n",
            r#""\x41""#,
            LikeBefore,
            "{\"a\": \"A\"}\n",
            r#"the quotes of "\x41" are read as YAML and are not part of the text"#,
        ),
        (
            "{\"a\": \"x\"}\n",
            r#""\u00e9\/\\x\"""#,
            LikeBefore,
            "{\"a\": \"\\u00e9\\/\\\\x\\\"\"}\n",
            r#"the quotes of "\u00e9\/\\x\"" are read as YAML and are not part of the text"#,
        ),
        ("a: !t  &x   |\n  x\n", "z", LikeBefore, "a: !t  &x   z\n", ""),
        // for programs with YAML 1.1 these characters are line breaks
        ("a: !b x\n", "1\n\u{85}2", LikeBefore, "a: !b \"1\\n\\x852\"\n", ""),
        ("a: !b x\n", "1\u{2028}2", LikeBefore, "a: !b \"1\\u20282\"\n", ""),
        // PyYAML refuses these characters without an escape and the tab without quotes
        ("a: 'x'\n", "1\u{7f}2", LikeBefore, "a: \"1\\x7F2\"\n", ""),
        ("a: 'x'\n", "1\u{ffff}2", Text, "a: \"1\\uFFFF2\"\n", ""),
        ("a: x\n", "1\t2", LikeBefore, "a: \"1\\t2\"\n", ""),
        ("a: !b x\n", "1\t2", LikeBefore, "a: !b \"1\\t2\"\n", ""),
        (
            "a: text\n",
            "null",
            LikeBefore,
            "a: \"null\"\n",
            "the old value is a text, so null is written as a text too",
        ),
        (
            "a: text\n",
            "12:30",
            LikeBefore,
            "a: \"12:30\"\n",
            "the old value is a text, so 12:30 is written as a text too",
        ),
        ("a: 80:80\n", "8080:80", LikeBefore, "a: 8080:80\n", ""),
        ("a: text\n", "192.168.1.1", LikeBefore, "a: 192.168.1.1\n", ""),
        (
            "a: text\n",
            "[a, b]",
            LikeBefore,
            "a: \"[a, b]\"\n",
            "the old value is a text, so [a, b] is written as a text too",
        ),
        (
            "a: text\n",
            "\"8080\"",
            LikeBefore,
            "a: \"8080\"\n",
            "the quotes of \"8080\" are read as YAML and are not part of the text",
        ),
        (
            "a: text\n",
            " 'it''s' ",
            LikeBefore,
            "a: 'it''s'\n",
            "the quotes of 'it''s' are read as YAML and are not part of the text",
        ),
        ("a: text\n", "\"8080\"", Text, "a: \"\\\"8080\\\"\"\n", ""),
        ("a: text\n", "\"8080\"", Yaml, "a: \"8080\"\n", ""),
        ("a:\n", "\"8080\"", LikeBefore, "a: \"8080\"\n", ""),
        ("a: text\n", "say \"hi\"", LikeBefore, "a: say \"hi\"\n", ""),
        ("a: x\r\n", "'b\n\n  c'", LikeBefore, "a: 'b\r\n\r\n    c'\r\n", ""),
        ("a: text\n", "a, b #c", LikeBefore, "a: \"a, b #c\"\n", ""),
        (
            "a: x@1f # v7\n",
            "x@v8 # v8",
            LikeBefore,
            "a: \"x@v8 # v8\" # v7\n",
            "# v8 is a part of the text and not a comment",
        ),
        ("a: x@1f # v7\n", "x@v8 # v8", Text, "a: \"x@v8 # v8\" # v7\n", ""),
        ("a: \"x # y\"\n", "x # z", LikeBefore, "a: \"x # z\"\n", ""),
        (
            "a: x@1f # v7.1\n",
            "x@2e",
            LikeBefore,
            "a: x@2e # v7.1\n",
            "the comment behind the value stays, so it can still be about the old one",
        ),
        (
            "a: x@1f # b/x@v7\n",
            "x@2e",
            LikeBefore,
            "a: x@2e # b/x@v7\n",
            "the comment behind the value stays, so it can still be about the old one",
        ),
        ("a: x@1f # v7\n", "x@1f", LikeBefore, "a: x@1f # v7\n", ""),
        ("a: x@1f # as in #7\n", "x@2e", LikeBefore, "a: x@2e # as in #7\n", ""),
        ("a: text\nb: 1\n", "x\ny", LikeBefore, "a: |-\n  x\n  y\nb: 1\n", ""),
        (
            "a: \"text\"\nb: 1\n",
            "x\ny\n",
            LikeBefore,
            "a: \"x\\ny\\n\"\nb: 1\n",
            "",
        ),
        (
            "a: |\n  x\n  y\nb: 1\n",
            "5",
            LikeBefore,
            "a: \"5\"\nb: 1\n",
            "the old value is a text, so 5 is written as a text too",
        ),
        (
            "a: &x !!str 5\n",
            "7",
            LikeBefore,
            "a: &x !!str 7\n",
            "the old value is a text, so 7 is written as a text too",
        ),
        ("a: !Sub \"${x}\"\n", "${y}", LikeBefore, "a: !Sub \"${y}\"\n", ""),
        ("a: !Ref One\n", "Two", LikeBefore, "a: !Ref Two\n", ""),
        ("a: !Ref One\n", "!Ref Two", LikeBefore, "a: !Ref Two\n", ""),
        ("a: &x !Ref One\n", "!Ref Two", LikeBefore, "a: &x !Ref Two\n", ""),
        (
            "a: !Sub \"${x}\"\n",
            "!GetAtt x.Arn",
            LikeBefore,
            "a: !GetAtt x.Arn\n",
            "the value was of the type !Sub and is now of the type !GetAtt",
        ),
        ("a: !Ref One\n", "!Join [a, [b]]", LikeBefore, "a: !Join [a, [b]]\n", ""),
        ("a: !Ref One\n", "!Ref Two", Text, "a: !Ref \"!Ref Two\"\n", ""),
        (
            "a: !expr x\n",
            "!y",
            LikeBefore,
            "a: !expr \"!y\"\n",
            "the old value is a text, so !y is written as a text too",
        ),
        (
            "a: One\n",
            "!Ref Two",
            LikeBefore,
            "a: \"!Ref Two\"\n",
            "the old value is a text, so !Ref Two is written as a text too",
        ),
        ("a: 8080\n", "9090", LikeBefore, "a: 9090\n", ""),
        (
            "a: 3.9\n",
            "3.10",
            LikeBefore,
            "a: 3.10\n",
            "3.10 is read as the number 3.1",
        ),
        (
            "a: 1\n",
            "x",
            LikeBefore,
            "a: x\n",
            "the value was a number and is now a text",
        ),
        ("a: true\n", "false", LikeBefore, "a: false\n", ""),
        (
            "a: yes\n",
            "no",
            LikeBefore,
            "a: no\n",
            "programs with YAML 1.1 read no as true or false, others as a text",
        ),
        (
            "a: 'yes'\n",
            "no",
            LikeBefore,
            "a: 'no'\n",
            "the old value is a text, so no is written as a text too",
        ),
        (
            "a: 12:30\n",
            "13:45",
            LikeBefore,
            "a: 13:45\n",
            "programs with YAML 1.1 read 13:45 as a number, others as a text",
        ),
        (
            "a: 5\n",
            "010",
            LikeBefore,
            "a: 010\n",
            "programs with YAML 1.1 read 010 as an octal number",
        ),
        ("a:\n", "5", LikeBefore, "a: 5\n", ""),
        ("a: [1]\n", "[2, 3]", LikeBefore, "a: [2, 3]\n", ""),
        ("a: 5\n", "6", Text, "a: \"6\"\n", ""),
        (
            "a: 1\n",
            "abc #123",
            LikeBefore,
            "a: abc #123\n",
            "#123 is read as a comment",
        ),
        ("a: x\n", "abc #123", Yaml, "a: abc #123\n", "#123 is read as a comment"),
        (
            "a: 1\n",
            "'abc' # why",
            LikeBefore,
            "a: 'abc' # why\n",
            "the value was a number and is now a text",
        ),
        ("a: [1]\n", "[2, 3] # why", LikeBefore, "a: [2, 3] # why\n", ""),
        (
            "a: 1\n",
            "2 # why\n# and more",
            LikeBefore,
            "a: 2 # why\n  # and more\n",
            "",
        ),
        ("a: 1\n", "abc #123", Text, "a: \"abc #123\"\n", ""),
        ("a: 1\n", "--- 8080", LikeBefore, "a: 8080\n", MARK),
        ("{\"a\": 1}\n", "--- x", LikeBefore, "{\"a\": \"x\"}\n", MARK),
        // a text keeps it, and whoever writes YAML knows it
        ("a: b\n", "--- x", LikeBefore, "a: \"--- x\"\n", ""),
        ("a: 1\n", "--- x", Text, "a: \"--- x\"\n", ""),
        ("a: 1\n", "--- 5", Yaml, "a: 5\n", ""),
        ("a: 1\n", "--- [x]", LikeBefore, "a: [x]\n", ""),
        ("a: 1\n", "---\n5\n", LikeBefore, "a: 5\n", ""),
        ("a: x\n", "\"y\"", Text, "a: \"\\\"y\\\"\"\n", ""),
        ("a: x\n", "", Text, "a: \"\"\n", ""),
        ("a: \"x\"\n", "[a, b]", Yaml, "a: [a, b]\n", ""),
        (
            "a: \"3.9\"\n",
            "5",
            Yaml,
            "a: 5\n",
            "the value was a text and is now a number",
        ),
    ] {
        let options = SetOptions {
            read_as,
            creates_path: false,
        };
        let changed = set_with(text, "a", value, options).unwrap_or_else(|problem| panic!("{value}: {problem}"));
        let notes: Vec<_> = changed.notes.iter().map(|note| note.message.as_str()).collect();
        assert_eq!(
            (changed.text.as_str(), notes.join("|").as_str()),
            (expected, note),
            "{text:?} gets {value:?}"
        );
    }
    let changed = set_with("a: &x 1\nb: *x\n", "a", "2", SetOptions::default()).unwrap();
    assert_eq!(
        changed.notes[0].to_string(),
        "line 2, column 4: the alias *x gets the new value too"
    );
    let added = set_with("a: &x {b: 1}\nc: *x\n", "a.d", "2", SetOptions::default()).unwrap();
    let notes: Vec<_> = added.notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        [
            "a.d is a new key",
            "line 2, column 4: the alias *x gets the new value too"
        ]
    );
    assert_eq!(
        set("a: &x '1'\nb: *x\n", "b", "2", ReadAs::LikeBefore),
        "a: &x '1'\nb: \"2\"\n"
    );
    assert_eq!(
        set("a: {b: text}\n", "a.b", "x\ny", ReadAs::LikeBefore),
        "a: {b: \"x\\ny\"}\n"
    );
}

#[test]
fn a_new_text_keeps_its_lines() {
    const LINES: &str = "the new value is written as a text with all its lines";
    for (text, path, value, expected) in [
        ("a: 1\n", "b", "one\ntwo\nthree", "a: 1\nb: |-\n  one\n  two\n  three\n"),
        ("a: 1 # c\n", "a", "one\n\ntwo\n", "a: | # c\n  one\n\n  two\n"),
        ("a:\nb: 1\n", "a", "one\n  two", "a: |-\n  one\n    two\nb: 1\n"),
        ("- 1\n", "[+]", "one\ntwo", "- 1\n- |-\n  one\n  two\n"),
        ("a: {b: 1}\n", "a.b", "one\ntwo", "a: {b: \"one\\ntwo\"}\n"),
        ("{\"a\": 1}\n", "a", "one\ntwo", "{\"a\": \"one\\ntwo\"}\n"),
        ("{\"a\": 1}\n", "b", "# x\ntwo", "{\"a\": 1, \"b\": \"# x\\ntwo\"}\n"),
        ("a: {}\n", "a", "one\ntwo", "a: |-\n  one\n  two\n"),
        // lines with # are a part of the text, also if there is nothing else
        (
            "a: 1\n",
            "a",
            "#!/bin/bash\n# x\nset -e\nls # y",
            "a: |-\n  #!/bin/bash\n  # x\n  set -e\n  ls # y\n",
        ),
        ("a: 1\n", "a", "# x\n# y", "a: |-\n  # x\n  # y\n"),
        ("a: 1\n", "a", "yes\nno", "a: |-\n  yes\n  no\n"),
        ("a: 1\n", "a", "one\n...", "a: |-\n  one\n  ...\n"),
        ("a: 1\n", "a", "---\none\ntwo", "a: |-\n  ---\n  one\n  two\n"),
        ("a: 1\n", "a", "--- one\ntwo", "a: |-\n  --- one\n  two\n"),
        ("{\"a\": 1}\n", "a", "---\none", "{\"a\": \"---\\none\"}\n"),
        // an alias keeps its anchor
        ("a: &x 1\nb: *x\n", "a", "one\ntwo", "a: &x |-\n  one\n  two\nb: *x\n"),
        ("a: &x {}\nb: *x\n", "a", "one\ntwo", "a: &x |-\n  one\n  two\nb: *x\n"),
    ] {
        let changed = set_with(text, path, value, SetOptions::default()).unwrap_or_else(|problem| panic!("{problem}"));
        assert_eq!(changed.text, expected, "{value:?}");
        let has_note = |note: &Note| note.message == LINES && note.advice == Some(Advice::ReadAsYaml);
        assert!(changed.notes.iter().any(has_note), "{value:?}");
        let tree = parse(&changed.text);
        let place = tree.find(0, &path.replace('+', "1").parse().unwrap()).unwrap();
        assert_eq!(tree.value(place.value), value);
        if path != "[+]" {
            assert_eq!(set(expected, path, value, ReadAs::LikeBefore), expected, "twice");
        }
    }
    for (value, read_as, expected) in [
        // one line stays as it was, and so does everything else that YAML has a sign for
        ("one\n", ReadAs::LikeBefore, "a: one\n"),
        ("\none\n\n", ReadAs::LikeBefore, "a: one\n"),
        ("8080\n# x", ReadAs::LikeBefore, "a: 8080\n  # x\n"),
        ("b: 1\nc: 2", ReadAs::LikeBefore, "a:\n  b: 1\n  c: 2\n"),
        ("- b\n- c", ReadAs::LikeBefore, "a:\n  - b\n  - c\n"),
        ("|\n  b\n  c", ReadAs::LikeBefore, "a: |-\n  b\n  c\n"),
        ("\"b\nc\"", ReadAs::LikeBefore, "a: \"b\n  c\"\n"),
        ("!t b\nc", ReadAs::LikeBefore, "a: !t b\n  c\n"),
        ("---\nb: 1", ReadAs::LikeBefore, "a:\n  b: 1\n"),
        ("b\nc", ReadAs::Yaml, "a: b\n  c\n"),
    ] {
        assert_eq!(set("a: 1\n", "a", value, read_as), expected, "{value:?}");
    }
}

#[test]
fn a_text_from_windows_gets_normal_line_breaks() {
    const NOTE: &str = "the line breaks of Windows in the new value are written as normal ones";
    let said = |text: &str, value: &str, options| {
        let changed = set_with(text, "a", value, options).unwrap();
        let has_note = changed.notes.iter().any(|note| note.message == NOTE);
        (changed.text, has_note)
    };
    let expected = "a: |-\n  one\n  two\n";
    for (text, expected) in [
        ("a: 1\n", expected),
        ("a: x\n", expected),
        ("a: \"one\\r\\ntwo\"\n", "a: \"one\\ntwo\"\n"),
        ("a: 1\r\n", "a: |-\r\n  one\r\n  two\r\n"),
        ("{\"a\": \"x\"}\n", "{\"a\": \"one\\ntwo\"}\n"),
    ] {
        let found = said(text, "one\r\ntwo", SetOptions::default());
        assert_eq!(found, (expected.to_string(), true), "{text:?}");
        let again = said(expected, "one\r\ntwo", SetOptions::default());
        assert_eq!(again, (expected.to_string(), false), "twice, {text:?}");
    }
    let as_text = SetOptions {
        read_as: ReadAs::Text,
        creates_path: false,
    };
    assert_eq!(
        said("a: x\n", "one\r\ntwo", as_text),
        ("a: \"one\\r\\ntwo\"\n".into(), false)
    );
    let map = said("a: 1\n", "b: 1\r\nc: 2\r\n", SetOptions::default());
    assert_eq!(map, ("a:\n  b: 1\n  c: 2\n".into(), false));
}

#[test]
fn a_block_text_with_an_old_line_break_can_stand_in_brackets() {
    for (value, expected) in [
        ("|-\n  one\u{2028}two", "a: {b: \"one\\u2028two\"}\n"),
        (">-\n  one\u{85}two", "a: {b: \"one\\x85two\"}\n"),
        ("- |-\n  one\u{2029}two", "a: {b: [\"one\\u2029two\"]}\n"),
    ] {
        assert_eq!(
            set("a: {b: 1}\n", "a.b", value, ReadAs::LikeBefore),
            expected,
            "{value:?}"
        );
    }
}

#[test]
fn a_note_says_if_lines_are_read_as_yaml() {
    let notes = |value: &str, read_as| {
        let options = SetOptions {
            read_as,
            creates_path: false,
        };
        let changed = set_with("a: {}\n", "a", value, options).unwrap();
        changed.notes.into_iter().map(|note| note.message).collect::<Vec<_>>()
    };
    let joined = "YAML joins the lines of the new value, because there is no | in front of them";
    assert_eq!(notes("b\nc", ReadAs::Yaml), [joined]);
    assert_eq!(notes("!t b\nc", ReadAs::LikeBefore), [joined]);
    let options = SetOptions {
        read_as: ReadAs::Yaml,
        creates_path: false,
    };
    let in_json = set_with("{\"a\": {}}\n", "a", "b\nc", options).unwrap();
    assert_eq!(
        (in_json.text.as_str(), in_json.notes[0].message.as_str()),
        ("{\"a\": \"b c\"}\n", joined)
    );
    let map = "the new value is read as a map, and its lines with # as comments";
    let list = "the new value is read as a list, and its lines with # as comments";
    let colon = "the new value is read as a map, because it has a colon with a blank behind it";
    for (value, expected) in [
        ("#!/bin/bash\necho: x", map),
        ("# News\n- one\n- two", list),
        ("echo \"Status: done\"", colon),
        ("curl -H 'Accept: x' y", colon),
        ("test $A && echo B: C", colon),
    ] {
        assert_eq!(notes(value, ReadAs::LikeBefore), [expected], "{value:?}");
        assert_eq!(notes(value, ReadAs::Yaml), [""; 0], "{value:?}");
    }
    let lost = "the lines with # beside the new text are read as comments";
    for value in ["# x\n\"b\"", "# x\n|\n  b", "'b'\n# x"] {
        assert_eq!(notes(value, ReadAs::LikeBefore), [lost], "{value:?}");
    }
    for value in [
        "# x\n8080",
        "\"b\n# c\"",
        "b: 1\nc: 2",
        "b:\n  # x\n  c: 2",
        "\"b c\": 1",
        "b c: 1",
        "{b: '# x'}",
        "[b, 'c: d']",
    ] {
        assert_eq!(notes(value, ReadAs::LikeBefore), [""; 0], "{value:?}");
    }
}

#[test]
fn a_text_that_is_there_already_keeps_its_form() {
    for (text, value) in [
        ("a: >-\n  one\n  two\nb: 1\n", "one two"),
        ("a: >\n  one\n  two\n\n  three\nb: 1\n", "one two\nthree\n"),
        ("a: >2-\n\n    one\n  two\n", "\n  one\ntwo"),
        ("a: |-  # c\n  one\n", "one"),
        ("a: |  \n  one\n  two\n", "one\ntwo\n"),
        ("a: |2\n\n    one\n", "\n  one\n"),
        ("a: |+\n  one\n\nb: 1\n", "one\n\n"),
        ("a: |\n  one", "one"),
        ("a: one\n  two\n\n  three # c\n", "one two\nthree"),
        ("a:\n\n  one\n", "one"),
        ("a: 'one\n\n  it''s'\n", "one\nit's"),
        ("a: \"one\n  two\\\n  three\"\n", "one twothree"),
        ("a: \"\\u00e4\"\n", "\u{e4}"),
        ("{\"a\": \"\\u00e4\"}\n", "\u{e4}"),
        ("a: &x   one\nb: *x\n", "one"),
        ("a: !t >\n  one\n  two\n", "one two\n"),
        ("a: ...\n", "..."),
        ("# c\na: ---\n", "---"),
        ("a: \"8080\"\n", "8080"),
    ] {
        for read_as in [ReadAs::LikeBefore, ReadAs::Text] {
            assert_eq!(set(text, "a", value, read_as), text, "{value:?}");
        }
    }
    for (text, value, read_as, expected) in [
        (
            "a: >-\n  one\n  two\n",
            "\"one two\"",
            ReadAs::LikeBefore,
            "a: \"one two\"\n",
        ),
        ("a: one\n  two\n", "one two", ReadAs::Yaml, "a: one two\n"),
        ("a: 1\n", "1", ReadAs::Text, "a: \"1\"\n"),
        ("a: yes\n", "yes", ReadAs::Text, "a: \"yes\"\n"),
        ("a:\n", "", ReadAs::Text, "a: \"\"\n"),
        ("a: &x one\nb: *x\n", "one", ReadAs::LikeBefore, "a: &x one\nb: *x\n"),
    ] {
        assert_eq!(set(text, "a", value, read_as), expected, "{value:?}");
    }
}

#[test]
fn new_entries_stand_like_the_others() {
    for (name, text, path, value, creates_path, expected) in [
        ("key at the end", "a: 1\nb: 2\n", "c", "3", false, "a: 1\nb: 2\nc: 3\n"),
        (
            "above three dots",
            "a: 1\n... # c\n",
            "b",
            "2",
            false,
            "a: 1\nb: 2\n... # c\n",
        ),
        (
            "same indentation",
            "a:\n    b: 1\nc: 2\n",
            "a.d",
            "3",
            false,
            "a:\n    b: 1\n    d: 3\nc: 2\n",
        ),
        (
            "key after a deep value",
            "a:\n  b:\n    - c: 1\n      d: 2\ne: 3\n",
            "a.f",
            "4",
            false,
            "a:\n  b:\n    - c: 1\n      d: 2\n  f: 4\ne: 3\n",
        ),
        (
            "key on the line of a dash",
            "- a: 1\n- b: 2\n",
            "[0].c",
            "3",
            false,
            "- a: 1\n  c: 3\n- b: 2\n",
        ),
        ("quoted key", "a: 1\n", "\"on\"", "x", false, "a: 1\n\"on\": x\n"),
        (
            "key with a dot",
            "a.yml: 1\n",
            "\"b.yml\"",
            "2",
            false,
            "a.yml: 1\nb.yml: 2\n",
        ),
        (
            "map",
            "a: 1\nb: 2\n",
            "c",
            "d: 3\ne:\n- 4\n",
            false,
            "a: 1\nb: 2\nc:\n  d: 3\n  e:\n  - 4\n",
        ),
        (
            "lines",
            "a: 1\nb: 2\n",
            "c",
            "|\n x\n y\n",
            false,
            "a: 1\nb: 2\nc: |\n x\n y\n",
        ),
        (
            "comment beside the last value",
            "a: 1 # one\n",
            "b",
            "2",
            false,
            "a: 1 # one\nb: 2\n",
        ),
        (
            "comments directly below",
            "a:\n  b: 1\n  # - below\n\n  # apart\nc: 2\n",
            "a.d",
            "3",
            false,
            "a:\n  b: 1\n  # - below\n  d: 3\n\n  # apart\nc: 2\n",
        ),
        (
            "comment of the last entry after an empty line",
            "a:\n  b:\n    c: 1\n\n    # - d\n\n  # apart\n\n# far\n",
            "a.e",
            "3",
            false,
            "a:\n  b:\n    c: 1\n\n    # - d\n  e: 3\n\n  # apart\n\n# far\n",
        ),
        (
            "comment of the last item after an empty line",
            "a:\n  - b: 1\n\n    # c: 2\nd: 1\n",
            "a[+]",
            "3",
            false,
            "a:\n  - b: 1\n\n    # c: 2\n  - 3\nd: 1\n",
        ),
        (
            "comments of the last entry at two columns",
            "a:\n  b: 1\n\n  # c:\n    # d: 1\n",
            "a.e",
            "3",
            false,
            "a:\n  b: 1\n\n  # c:\n    # d: 1\n  e: 3\n",
        ),
        (
            "comments behind one that is further left",
            "a:\n  b: 1\n\n# c\n    # d\n",
            "a.e",
            "3",
            false,
            "a:\n  b: 1\n  e: 3\n\n# c\n    # d\n",
        ),
        (
            "last line of a file",
            "a: 1\n\n# vim: ts=2\n",
            "b",
            "2",
            false,
            "a: 1\nb: 2\n\n# vim: ts=2\n",
        ),
        ("no line break at the end", "a: 1", "b", "2", false, "a: 1\nb: 2"),
        (
            "lines without a break at the end",
            "a: |\n  x",
            "b",
            "2",
            false,
            "a: |-\n  x\nb: 2",
        ),
        (
            "kept blank lines",
            "a: |+\n  x\n\n",
            "b",
            "2",
            false,
            "a: |+\n  x\n\nb: 2\n",
        ),
        (
            "blank lines between all",
            "a: 1\n\nb: 2\n\n# c\nc: 3\n",
            "d",
            "4",
            false,
            "a: 1\n\nb: 2\n\n# c\nc: 3\n\nd: 4\n",
        ),
        (
            "windows line endings",
            "a:\r\n  b: 1\r\n",
            "a.c",
            "2",
            false,
            "a:\r\n  b: 1\r\n  c: 2\r\n",
        ),
        ("end of a document", "a: 1\n...\n", "b", "2", false, "a: 1\nb: 2\n...\n"),
        (
            "first of two documents",
            "a: 1\n---\nb: 2\n",
            "c",
            "3",
            false,
            "a: 1\nc: 3\n---\nb: 2\n",
        ),
        ("question mark", "? a\n: 1\n", "b", "2", false, "? a\n: 1\nb: 2\n"),
        (
            "item",
            "a:\n  - 1\nb: 2\n",
            "a[+]",
            "3",
            false,
            "a:\n  - 1\n  - 3\nb: 2\n",
        ),
        (
            "item without indentation",
            "a:\n- 1\nb: 2\n",
            "a[+]",
            "3",
            false,
            "a:\n- 1\n- 3\nb: 2\n",
        ),
        (
            "item after an item that is a comment",
            "a:\n  - 80\n  # - 443\nb: 1\n",
            "a[+]",
            "8080",
            false,
            "a:\n  - 80\n  # - 443\n  - 8080\nb: 1\n",
        ),
        (
            "map over lines as an item",
            "a:\n  - b: 1\n",
            "a[+]",
            "b: 2\nc: 3\n",
            false,
            "a:\n  - b: 1\n  - b: 2\n    c: 3\n",
        ),
        (
            "list in a list",
            "- - 1\n  - 2\n",
            "[0][+]",
            "3",
            false,
            "- - 1\n  - 2\n  - 3\n",
        ),
        (
            "key inside braces",
            "a: {b: 1} # c\n",
            "a.c",
            "2",
            false,
            "a: {b: 1, c: 2} # c\n",
        ),
        (
            "item inside brackets",
            "a: [1, 2]\n",
            "a[+]",
            "x, y",
            false,
            "a: [1, 2, \"x, y\"]\n",
        ),
        (
            "comma at the end",
            "a: [1, 2,]\n",
            "a[+]",
            "3",
            false,
            "a: [1, 2, 3,]\n",
        ),
        (
            "after an empty value",
            "{a: 1, b:}\n",
            "c",
            "3",
            false,
            "{a: 1, b: , c: 3}\n",
        ),
        (
            "after an empty value in a list",
            "[a:]\n",
            "[+]",
            "3",
            false,
            "[a: , 3]\n",
        ),
        (
            "after a tag",
            "{a: !!null }\n",
            "c",
            "3",
            false,
            "{a: !!null , c: 3 }\n",
        ),
        ("a tag in brackets", "{a: 1}\n", "c", "!x", false, "{a: 1, c: !x }\n"),
        (
            "a tag and an anchor in brackets",
            "[1]\n",
            "[+]",
            "&y !x",
            false,
            "[1, &y !x ]\n",
        ),
        (
            "brackets over lines",
            "a: [\n  1, # one\n  2 # two, 2\n]\n",
            "a[+]",
            "3",
            false,
            "a: [\n  1, # one\n  2, # two, 2\n  3\n]\n",
        ),
        (
            "brackets over lines with a comma",
            "a: [\n  1,\n  2, # two\n]\n",
            "a[+]",
            "3",
            false,
            "a: [\n  1,\n  2, # two\n  3,\n]\n",
        ),
        (
            "json",
            "{\n  \"a\": 1,\n  \"b\": {\"c\": \"d\"}\n}\n",
            "b.e",
            "f",
            false,
            "{\n  \"a\": 1,\n  \"b\": {\"c\": \"d\", \"e\": \"f\"}\n}\n",
        ),
        (
            "json over lines",
            "{\n  \"a\": 1\n}\n",
            "b",
            "[1, \"x\"]",
            false,
            "{\n  \"a\": 1,\n  \"b\": [1, \"x\"]\n}\n",
        ),
        (
            "map inside braces",
            "a: {b: 1}\n",
            "a.c",
            "d: 1\ne: 2\n",
            false,
            "a: {b: 1, c: {d: 1, e: 2}}\n",
        ),
        ("empty value", "a:\nb: 1\n", "a.c", "2", false, "a:\n  c: 2\nb: 1\n"),
        (
            "empty value with a comment",
            "a: # why\nb: 1\n",
            "a[+]",
            "2",
            false,
            "a: # why\n  - 2\nb: 1\n",
        ),
        (
            "empty map",
            "a: {} # why\nb: 1\n",
            "a.c",
            "2",
            false,
            "a: # why\n  c: 2\nb: 1\n",
        ),
        ("empty list", "a: []\n", "a[+]", "2", false, "a:\n  - 2\n"),
        (
            "empty list inside braces",
            "a: {b: []}\n",
            "a.b[+]",
            "2",
            false,
            "a: {b: [2]}\n",
        ),
        (
            "empty map with an anchor",
            "a: &x {}\nb: *x\n",
            "a.c",
            "2",
            false,
            "a: &x\n  c: 2\nb: *x\n",
        ),
        ("empty file", "", "a", "1", false, "a: 1\n"),
        (
            "empty file, and blanks after a comment",
            "",
            "a",
            "5 # c \t",
            false,
            "a: 5 # c \t\n",
        ),
        (
            "only a comment, and blanks after both",
            "# b  \n",
            "a",
            "5 # c  ",
            false,
            "# b  \na: 5 # c  \n",
        ),
        (
            "new key, and blanks after a comment",
            "b: 1\n",
            "a",
            "5 # c  ",
            false,
            "b: 1\na: 5 # c  \n",
        ),
        ("only a byte order mark", "\u{FEFF}", "a", "1", false, "\u{FEFF}a: 1\n"),
        (
            "below a text that keeps its empty lines",
            "a: 1\n\nb: |+\n  x\n",
            "c",
            "2",
            false,
            "a: 1\n\nb: |+\n  x\nc: 2\n",
        ),
        (
            "below a comment after such a text",
            "a: 1\n\nb: |+\n  x\n# c\n",
            "d",
            "2",
            false,
            "a: 1\n\nb: |+\n  x\n# c\n\nd: 2\n",
        ),
        ("only a comment", "# c\n", "a", "1", false, "# c\na: 1\n"),
        ("only the mark of a document", "---", "a", "1", false, "---\na: 1\n"),
        ("whole path", "a: 1\n", "b.c.d", "2", true, "a: 1\nb:\n  c:\n    d: 2\n"),
        (
            "whole path with a list",
            "a: 1\n",
            "b.c[+].d",
            "x",
            true,
            "a: 1\nb:\n  c:\n    - d: x\n",
        ),
        ("whole path in an empty file", "", "a.b", "1", true, "a:\n  b: 1\n"),
        // PyYAML refuses &w{x: 1}
        (
            "behind an anchor in brackets",
            "a: {k: &w}\n",
            "a.k.x",
            "1",
            false,
            "a: {k: &w {x: 1}}\n",
        ),
        (
            "rest of a path",
            "a:\n    b: 1\n",
            "a.c.d",
            "2",
            true,
            "a:\n    b: 1\n    c:\n        d: 2\n",
        ),
        (
            "rest of a path inside braces",
            "a: {b: 1}\n",
            "a.c.d",
            "2",
            true,
            "a: {b: 1, c: {d: 2}}\n",
        ),
        (
            "lines at the end of a whole path",
            "a: 1\n",
            "b.c",
            "|\n  x\n\n   y\n",
            true,
            "a: 1\nb:\n  c: |\n    x\n\n     y\n",
        ),
        (
            "text before an action",
            "{{ if x }}\na:\n  b: 1\n{{ end }}\nc: 1\n",
            "a.d",
            "2",
            false,
            "{{ if x }}\na:\n  b: 1\n  d: 2\n{{ end }}\nc: 1\n",
        ),
    ] {
        let options = SetOptions {
            read_as: ReadAs::LikeBefore,
            creates_path,
        };
        let found = set_with(text, path, value, options);
        let found = found.map_or_else(|problem| problem.to_string(), |changed| changed.text);
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn missing_steps_are_named() {
    let problem = set_with("a: 1\n", "b.c.d", "1", SetOptions::default()).unwrap_err();
    assert_eq!(problem.code, "missing-steps");
    assert!(
        problem
            .message
            .ends_with("the keys are a. The rest of the path is missing too"),
        "{problem}"
    );
    for (text, path, expected) in [
        ("a: 1\n", "b[0].c", "a new list starts with [+] and not with [0]"),
        ("a: [1]\n", "a[3]", "the list has 1 item"),
        ("a: &x {b: 1}\nc: *x\n", "c.d", "comes from the alias on line 2"),
        ("a: !my:null # c\n", "a.b", "an empty value, not a map"),
        ("{{ if x }}\na: 1\n{{ end }}\n", "b", "belongs to this value"),
        ("a:\n  b: {{ x }}-z\n{{ y }}\n", "a.c", "only the template decides"),
    ] {
        let options = SetOptions {
            creates_path: true,
            ..SetOptions::default()
        };
        let problem = set_with(text, path, "1", options).unwrap_err().to_string();
        assert!(problem.contains(expected), "{text:?} {path}: {problem}");
    }
}

#[test]
fn a_refused_step_changes_nothing() {
    let tree = parse("a: 1\nb: 2\n").valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor
        .set(0, &"a".parse().unwrap(), "5", SetOptions::default())
        .unwrap();
    assert!(
        editor
            .set(0, &"x.y".parse().unwrap(), "5", SetOptions::default())
            .is_err()
    );
    assert_eq!(editor.text(), "a: 5\nb: 2\n");
    let changed = editor.finish().unwrap();
    assert_eq!((changed.changes.len(), changed.proof.nodes()), (1, 5));
}

#[test]
fn a_new_alias_needs_its_anchor_above_it() {
    let options = SetOptions {
        creates_path: true,
        ..SetOptions::default()
    };
    let no_anchor = "the alias \"*x\" has no anchor before it";
    for (text, path, value, expected) in [
        ("a: 1\n", "b", "*x", no_anchor),
        ("a: 1\n", "a", "*x", no_anchor),
        ("a: 1\n", "b", "{c: [*x]}", no_anchor),
        ("a: 1\n", "b.c.d", "*x", no_anchor),
        ("a: [1]\n", "a[+]", "*x", no_anchor),
        ("a: []\n", "a[+]", "*x", no_anchor),
        ("a: {b: 1}\n", "a.c", "*x", no_anchor),
        ("{\"a\": 1}\n", "b", "*x", no_anchor),
        ("", "a", "*x", no_anchor),
        ("", "a.b", "[*x]", no_anchor),
        ("# c\n", "a", "{b: *x}", no_anchor),
        ("---\n", "a", "*x", no_anchor),
        ("a: 1\nb: &x 2\n", "a", "*x", "the anchor comes only further down"),
        ("", "a", "{b: *x, c: &x 1}", "the anchor comes only further down"),
        ("a: 1\n---\nb: &x 2\n", "a", "*x", no_anchor),
        ("a: *x\nb: 1\n", "b", "*x", no_anchor),
        ("a: *x\nb: 1\n", "b", "*y", "the alias \"*y\" has no anchor before it"),
        ("a: &x 1\n", "a", "[*x]", no_anchor),
    ] {
        let problem = set_with(text, path, value, options).unwrap_err();
        assert_eq!(problem.code, "unknown-alias", "{text:?} {value}: {problem}");
        assert!(problem.message.contains(expected), "{text:?} {value}: {problem}");
        assert_eq!(
            problem.place, None,
            "the new text is not written, so nobody can look there"
        );
    }
    for (text, path, value, expected) in [
        ("a: &x 1\n", "b", "*x", "a: &x 1\nb: *x\n"),
        ("a: &x 1\nb: 2\n", "b", "[*x]", "a: &x 1\nb: [*x]\n"),
        ("", "a", "{b: &x 1, c: *x}", "a: {b: &x 1, c: *x}\n"),
        ("a: 1\n", "b", "{b: &x 1, c: *x}", "a: 1\nb: {b: &x 1, c: *x}\n"),
        ("a: x\n", "a", "*x", "a: \"*x\"\n"),
    ] {
        let changed = set_with(text, path, value, options).unwrap();
        assert_eq!(changed.text, expected, "{text:?} {value}");
    }
}

#[test]
fn what_no_other_program_reads_is_not_written() {
    let long = "k".repeat(1025);
    let long_entry = format!("{long}: 1");
    for (text, path, value, code) in [
        ("a: 1\n", "a", "!größe 1", "letter-in-tag"),
        ("a: 1\n", "b", "[!<größe> 1]", "letter-in-tag"),
        ("a: !größe 1\n", "b", "!größe 1", "letter-in-tag"),
        ("", "a", "!größe 1", "letter-in-tag"),
        ("a: 1\n", &long, "1", "long-key"),
    ] {
        let problem = set_with(text, path, value, SetOptions::default()).unwrap_err();
        assert_eq!(problem.code, code, "{text:?}: {problem}");
    }
    assert_eq!(
        set("a: 1\n", "a", &long_entry, ReadAs::Yaml),
        format!("a: {{? {long_entry}}}\n")
    );
    let text = format!("a: !größe 1\n{long}: 1\nb: 1\n");
    assert_eq!(set(&text, "b", "2", ReadAs::Yaml), text.replace("b: 1", "b: 2"));
}

#[test]
fn a_new_anchor_must_not_take_over_an_old_alias() {
    for (path, value) in [("b", "&x 2"), ("b", "[&x 2]"), ("a[+]", "&x 2")] {
        let problem = set_with("a: [&x 1]\nb: 1\nc: *x\n", path, value, SetOptions::default()).unwrap_err();
        assert!(
            problem.message.contains("the alias *x would get another value"),
            "{problem}"
        );
        assert_eq!(
            problem.hint,
            "another anchor &x would come before it, use a different name for one of them"
        );
    }
}

#[test]
fn an_old_alias_without_an_anchor_is_in_nobodys_way() {
    for (path, value, expected) in [
        ("b", "2", "a: *x\nb: 2\n"),
        ("c", "3", "a: *x\nb: 1\nc: 3\n"),
        ("a", "2", "a: 2\nb: 1\n"),
        ("a", "*x", "a: *x\nb: 1\n"),
        ("b", "&x 1", "a: *x\nb: &x 1\n"),
    ] {
        assert_eq!(set("a: *x\nb: 1\n", path, value, ReadAs::Yaml), expected);
    }
    assert_eq!(set("a: 1\nb: *x\n", "a", "&x 2", ReadAs::Yaml), "a: &x 2\nb: *x\n");
    let text = "a:\n  b: *x\n  c: 1\n";
    let tree = parse(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor.replace(0, &"a".parse().unwrap(), "b: *x\nc: 2\n").unwrap();
    assert_eq!(editor.finish().unwrap().text, "a:\n  b: *x\n  c: 2\n");
}

#[test]
fn a_folded_text_keeps_its_lines() {
    let text =
        "a: >\n  The quick brown fox\n  jumps over the lazy dog.\n\n  A second paragraph\n  with two lines.\nb: 1\n";
    let value = "The quick brown fox jumps over the lazy dog.\nA second paragraph with two lines.\n";
    for (old, new, old_lines, new_lines) in [
        ("lines.", "rows.", "lines.", "rows."),
        ("jumps", "leaps", "jumps", "leaps"),
        ("quick", &"x".repeat(200), "quick", &"x".repeat(200)),
        ("lazy", "very old and lazy", "lazy", "very old and lazy"),
        // around a line break
        (
            "fox jumps",
            "fox that nobody knows jumps",
            "fox\n",
            "fox that nobody knows\n",
        ),
        ("fox jumps", "jumps", " fox\n", "\n"),
        ("fox jumps", "cat runs", "fox\n  jumps", "cat\n  runs"),
        ("fox jumps", "foxes", "fox\n  jumps", "foxes\n "),
        ("The quick brown fox", "It", "The quick brown fox", "It"),
        // paragraphs
        ("lines.\n", "lines.\nMore.\n", "lines.\n", "lines.\n\n  More.\n"),
        ("\nA", "\nMore.\nA", "\n  A", "\n  More.\n\n  A"),
        ("\nA", " A", "\n\n  A", " A"),
        ("\nA", "\n\nA", "\n  A", "\n\n  A"),
        (
            "A second paragraph with two lines.\n",
            "",
            "\n  A second paragraph\n  with two lines.\n",
            "",
        ),
        // the end
        (".\n", ".", ">", ">-"),
        ("lines.\n", "lines.\n\n", ">", ">+"),
    ] {
        let value = if old == ".\n" {
            value.trim_end().into()
        } else {
            value.replacen(old, new, 1)
        };
        let mut expected = text.replacen(old_lines, new_lines, 1);
        if new_lines == ">+" {
            expected = expected.replace("lines.\n", "lines.\n\n");
        }
        assert_eq!(
            set(text, "a", &value, ReadAs::LikeBefore),
            expected,
            "{old:?} became {new:?}"
        );
    }
    assert_eq!(set(text, "a", value, ReadAs::LikeBefore), text);
    for (value, expected) in [
        ("Something else", "a: Something else\nb: 1\n"),
        ("one\ntwo\n", "a: |\n  one\n  two\nb: 1\n"),
        // `>` cannot hold these
        (
            "The quick brown fox jumps \nover the lazy dog.",
            "a: |-\n  The quick brown fox jumps \n  over the lazy dog.\nb: 1\n",
        ),
        (
            "The quick brown fox:\n  jumps over the dog\n",
            "a: |\n  The quick brown fox:\n    jumps over the dog\nb: 1\n",
        ),
    ] {
        assert_eq!(set(text, "a", value, ReadAs::LikeBefore), expected);
    }
}

#[test]
fn a_text_over_several_lines_keeps_its_form() {
    for (text, value, expected) in [
        (
            "a: >-  # why\n    one two\n    three four\nb: 1\n",
            "one two three five",
            "a: >-  # why\n    one two\n    three five\nb: 1\n",
        ),
        ("a: >-\n  Short\nb: 1\n", "Other", "a: >-\n  Other\nb: 1\n"),
        (
            "a: >\n  Run:\n\n    make all\n    make test\n\n  and wait\n  a bit.\n",
            "Run:\n\n  make all\n  make check\n\nand wait a bit.\n",
            "a: >\n  Run:\n\n    make all\n    make check\n\n  and wait\n  a bit.\n",
        ),
        (
            "a: >+\n  one two\n  three four\n\n\nb: 1\n",
            "one two three five\n\n\n",
            "a: >+\n  one two\n  three five\n\n\nb: 1\n",
        ),
        (
            "a: >+\n  one two\n  three four\n\n\nb: 1\n",
            "one two\nthree\n\n\n",
            "a: >+\n  one two\n\n  three\n\n\nb: 1\n",
        ),
        (
            "a: >\r\n  one two\r\n  three four\r\n",
            "one two three five\nsix\n",
            "a: >\r\n  one two\r\n  three five\r\n\r\n  six\r\n",
        ),
        (
            "a: >\n  one two\n  three four",
            "one two three five",
            "a: >\n  one two\n  three five",
        ),
        (
            "a: >\n  one two\n  three four\n   ",
            "one two three five\n",
            "a: >\n  one two\n  three five\n",
        ),
        // lines behind |
        (
            "a: |\n    one\n    two\n    three\n",
            "one\n2\nthree\n",
            "a: |\n    one\n    2\n    three\n",
        ),
        (
            "a: |2-\n      one\n    two\n    three\n",
            "  one\ntwo\n3",
            "a: |2-\n    one\n  two\n  3\n",
        ),
        ("a: |\n    one\n    two\n", " one\ntwo\n", "a: |4\n     one\n    two\n"),
        ("a: |\n  npm ci\n  npm test\n", "npm test", "a: |-\n  npm test\n"),
        ("a: |\n  npm ci\n  npm test\n", "pnpm check", "a: pnpm check\n"),
        ("a: |\n  echo \"a: b\"\n", "echo \"a: c\"", "a: |-\n  echo \"a: c\"\n"),
        ("a: |\n  one\n  \n  two\n", "one\n\n2\n", "a: |\n  one\n  \n  2\n"),
        ("a: |+\n  one\n  two\n\nb: 1\n", "one\n2\n", "a: |\n  one\n  2\nb: 1\n"),
        ("a: |\n  one\n  two\n", "  one\n  ", "a: \"  one\\n  \"\n"),
        // quotes and none
        (
            "a: \"The \\\"quick\\\" fox\n     jumps \\x41 lot\" # c\n",
            "The \"quick\" fox jumps A bit",
            "a: \"The \\\"quick\\\" fox\n     jumps \\x41 bit\" # c\n",
        ),
        (
            "a: \"The quick fox\n  jumps a lot\"\n",
            "The quick fox jumps a lot\nand\tmore",
            "a: \"The quick fox\n  jumps a lot\\nand\\tmore\"\n",
        ),
        (
            "a: \"The quick \\\n    fox jumps \\\n    a lot\"\n",
            "The quick fox runs a lot",
            "a: \"The quick \\\n    fox runs \\\n    a lot\"\n",
        ),
        (
            "a: \"The quick fox\\\n  \\ jumps a\\\n  \\ lot\"\n",
            "The quick fox jumps a bit",
            "a: \"The quick fox\\\n  \\ jumps a\\\n  \\ bit\"\n",
        ),
        (
            "a: 'It''s a quick\n    fox'\n",
            "It's a slow 'fox'",
            "a: 'It''s a slow\n    ''fox'''\n",
        ),
        (
            "a: The quick fox\n  jumps a lot # c\n",
            "The quick fox jumps a bit",
            "a: The quick fox\n  jumps a bit # c\n",
        ),
        (
            "a:\n  The quick fox\n  jumps a lot\n",
            "The quick fox jumps a bit",
            "a:\n  The quick fox\n  jumps a bit\n",
        ),
        (
            "a: The quick fox\n  jumps a\tlot\n",
            "The slow fox jumps a\tlot",
            "a: The slow fox\n  jumps a\tlot\n",
        ),
        (
            "a: The quick fox\n  jumps a lot\n",
            "The quick fox: jumps a lot",
            "a: \"The quick fox: jumps a lot\"\n",
        ),
        (
            "a: The quick fox\n  jumps a lot\n",
            "The quick fox #1 jumps a lot",
            "a: \"The quick fox #1 jumps a lot\"\n",
        ),
        (
            "a: The quick fox\n  jumps a lot\n",
            "The quick fox - runs a lot",
            "a: The quick fox\n  - runs a lot\n",
        ),
        // what stands before the text stays
        (
            "a: &x !!str >-\n  one two\n  three\nb: *x\n",
            "one two 3",
            "a: &x !!str >-\n  one two\n  3\nb: *x\n",
        ),
        (
            "a: !Sub >-\n  one two\n  three\n",
            "one two 3",
            "a: !Sub >-\n  one two\n  3\n",
        ),
    ] {
        assert_eq!(
            set(text, "a", value, ReadAs::LikeBefore),
            expected,
            "{text:?} {value:?}"
        );
    }
    let list = "a: [The quick fox\n  jumps a lot, 2]\n";
    for (value, expected) in [
        ("The quick fox jumps a bit", "a: [The quick fox\n  jumps a bit, 2]\n"),
        ("The quick fox, jumps a lot", "a: [\"The quick fox, jumps a lot\", 2]\n"),
    ] {
        assert_eq!(set(list, "a[0]", value, ReadAs::Text), expected);
    }
    // quotes in the new value are the wish of the user
    assert_eq!(
        set("a: >-\n  one two\n", "a", "'one 2'", ReadAs::LikeBefore),
        "a: 'one 2'\n"
    );
    assert_eq!(set("a: >-\n  one two\n", "a", "one 2", ReadAs::Yaml), "a: one 2\n");
    // a number over several lines is no text
    assert_eq!(set("a: !!int\n  1\n", "a", "2", ReadAs::Text), "a: \"2\"\n");
}

#[test]
fn the_first_text_of_a_file_keeps_its_blank_lines() {
    for before in [
        "",
        "# c\n",
        "# c",
        "\n",
        "\u{feff}",
        "---\n",
        "---\n# c\n",
        "---\n# c",
        "# c\r\n",
    ] {
        for value in ["a\n", "a\n\n", "|+\n  a\n\n", "\n", "\n\n", " \n", "a\n\n\n b\n\n"] {
            let text = set(before, "new", value, ReadAs::Text);
            let tree = parse(&text).valid().unwrap();
            let found = tree.find(0, &"new".parse().unwrap()).unwrap();
            assert_eq!(tree.value(found.value), value, "{before:?} became {text:?}");
        }
    }
}

#[test]
fn empty_brackets_keep_their_comments_and_their_tag() {
    for (text, path, value, expected) in [
        // comments
        (
            "a: [\n  # names\n]\nb: 1\n",
            "a[+]",
            "x",
            "a: [\n  # names\n  x\n]\nb: 1\n",
        ),
        ("a: { # names\n}\n", "a.b", "1", "a: { # names\n  b: 1\n}\n"),
        ("{\n  # names\n}\n", "b", "x: 1\n", "{\n  # names\n  b: {x: 1}\n}\n"),
        ("a: &x # why\n  []\n", "a[+]", "1", "a: &x # why\n  [1]\n"),
        ("a: []  # why\n", "a[+]", "1", "a:  # why\n  - 1\n"),
        (
            "a: [\r\n  # names\r\n]\r\n",
            "a[+]",
            "x",
            "a: [\r\n  # names\r\n  x\r\n]\r\n",
        ),
        (
            "a: [\n  # names\n]\n",
            "a[+]",
            "1 # one",
            "a[+] cannot be added: a comment cannot be written around a value inside { } or [ ]",
        ),
        // tags
        ("a: !reset []\n", "a[+]", "1", "a: !reset\n  - 1\n"),
        ("a: !!set {}\nb: 1\n", "a.c", "null", "a: !!set\n  c: null\nb: 1\n"),
        ("a: &x !y {}\nb: *x\n", "a.c", "1", "a: !y &x\n  c: 1\nb: *x\n"),
        ("a: {b: !x []}\n", "a.b[+]", "1", "a: {b: !x [1]}\n"),
        ("--- ! {}\n", "a", "1", "--- !\na: 1\n"),
        (
            "%TAG !e! tag:example.com,2000:\n---\na: !e!x []\n",
            "a[+]",
            "1",
            "%TAG !e! tag:example.com,2000:\n---\na: !<tag:example.com,2000:x>\n  - 1\n",
        ),
        // its own anchor
        (
            "a: &x []\n",
            "a[+]",
            "*x",
            "a[+] cannot be added: the alias \"*x\" has no anchor before it",
        ),
    ] {
        assert_eq!(set(text, path, value, ReadAs::Yaml), expected, "{text:?}");
    }
}

#[test]
fn marks_of_a_document_do_not_go_behind_an_anchor() {
    for (value, expected) in [
        ("---\n5\n", "a: &x 5\nb: *x\n"),
        ("--- 5\n", "a: &x 5\nb: *x\n"),
        ("...\n5\n", "a: &x 5\nb: *x\n"),
        ("5\n...\n", "a: &x 5\nb: *x\n"),
        ("\u{FEFF}5\n", "a: &x 5\nb: *x\n"),
        ("\u{FEFF}---\n  c: 5\n  d: 6\n", "a: &x\n  c: 5\n  d: 6\nb: *x\n"),
        ("# c\n---\n5\n", "a: &x # c\n  5\nb: *x\n"),
        ("--- # c\n5\n", "a: &x # c\n  5\nb: *x\n"),
        ("--- |\n  c\n", "a: &x |\n  c\nb: *x\n"),
        ("--- !t\nc: 5\n", "a: &x !t\n  c: 5\nb: *x\n"),
        // a text can start with such a mark too
        ("--- --- c\n", "a: &x --- c\nb: *x\n"),
        ("# c\n--- ---c\n", "a: &x # c\n  ---c\nb: *x\n"),
        ("# c\n--- --- c\n  d\n", "a: &x # c\n   --- c\n    d\nb: *x\n"),
        ("# c\n--- ...", "a: &x # c\n   ...\nb: *x\n"),
    ] {
        assert_eq!(set("a: &x 1\nb: *x\n", "a", value, ReadAs::Yaml), expected, "{value:?}");
    }
}

#[test]
fn comments_behind_an_anchor_stay() {
    for (text, value, expected) in [
        ("a: &x # why\n  5\nb: 1\n", "6", "a: &x # why\n  6\nb: 1\n"),
        (
            "a: &x # why\n  # more\n  5 # five\n",
            "6",
            "a: &x # why\n  # more\n  6 # five\n",
        ),
        ("a: !!str # why\n  [5]\n", "6", "a: 6 # why\n"),
        ("a: &x # why\n  [5] # five\n", "[7]", "a: &x # why\n  [7] # five\n"),
        ("a: &x # why\n  5 # five\n", "c: 6", "a: &x # why\n  # five\n  c: 6\n"),
        (
            "a: &x # why\n  5 # five\n",
            "|\n  c\n",
            "a: # why\n  # five\n  &x |\n  c\n",
        ),
        ("a: &x # why\n  b: 5\n", "6", "a: &x 6 # why\n"),
        ("a: &x # why\n  b: 5 # five\n", "6", "a: # why\n  &x 6 # five\n"),
        ("- &x # why\n  5\n- 1\n", "c: 6", "- &x # why\n  c: 6\n- 1\n"),
    ] {
        let path = if text.starts_with('-') { "[0]" } else { "a" };
        assert_eq!(set(text, path, value, ReadAs::Yaml), expected, "{text:?}");
    }
    for (text, value, expected) in [
        ("&x # why\n5\n", "6", "&x # why\n6\n"),
        ("--- &x # why\nb: 5\n", "6", "--- &x 6 # why\n"),
        ("&x # why\n[5] # five\n", "c: 6", "# why\n&x\nc: 6\n# five\n"),
    ] {
        assert_eq!(set(text, "", value, ReadAs::Yaml), expected, "{text:?}");
    }
}

#[test]
fn a_new_comment_replaces_the_one_on_the_same_line() {
    for (text, path, value, expected) in [
        ("a: 80 # old\nb: 1\n", "a", "81 # new", "a: 81 # new\nb: 1\n"),
        ("a: 80 # c\nb: 1\n", "a", "80 # c", "a: 80 # c\nb: 1\n"),
        ("a: 80\nb: 1\n", "a", "80 # c", "a: 80 # c\nb: 1\n"),
        (
            "# x\na:   80   # old\n# y\n",
            "a",
            "9 # new",
            "# x\na:   9   # new\n# y\n",
        ),
        ("- 1 # one\n- 2 # two\n", "[1]", "3 # three", "- 1 # one\n- 3 # three\n"),
        ("a: # x\n  # y\n  1 # z\n", "a", "2 # c", "a: # x\n  # y\n  2 # c\n"),
        ("a: &x 1 # one\nb: *x\n", "a", "2 # two", "a: &x 2 # two\nb: *x\n"),
        ("a: [1, # in\n  2] # old\n", "a", "3 # new", "a: 3 # new\n"),
        ("5 # old\n", "", "6 # new", "6 # new\n"),
        // nothing to replace
        ("a: # todo\nb: 1\n", "a", "5 # c", "a: # todo\n  5 # c\nb: 1\n"),
        ("a:\n  b: 1 # one\n", "a", "5 # c", "a: # one\n  5 # c\n"),
        ("a: 1 # one\n", "a", "# two\n5 # c", "a: # one\n  # two\n  5 # c\n"),
    ] {
        assert_eq!(
            set(text, path, value, ReadAs::Yaml),
            expected,
            "{text:?} with {value:?}"
        );
    }
}

#[test]
fn comments_that_a_new_value_brings_again_stand_there_once() {
    for (text, value, expected) in [
        ("a: 80\nb: 1\n", "- 80 # web", "a:\n  - 80 # web\nb: 1\n"),
        ("a:\n  - 80 # web\nb: 1\n", "- 80 # web", "a:\n  - 80 # web\nb: 1\n"),
        ("a:\n  - 80 # web\nb: 1\n", "- 81 # api", "a:\n  - 81 # api\nb: 1\n"),
        ("a: # x\n  b: 1 # y\n", "b: 2 # z", "a: # x\n  b: 2 # z\n"),
        (
            "a:\n- 1 # x\nb: 1\n",
            "- 1 # x\n- 2 # y",
            "a:\n- 1 # x\n- 2 # y\nb: 1\n",
        ),
        (
            "a:\n  # u\n  - 1\n  # v\nb: 1\n",
            "# u\n- 2\n# v",
            "a:\n  # u\n  - 2\n  # v\nb: 1\n",
        ),
        ("a: 1\n  # v\nb: 1\n", "2\n# v", "a: 2\n  # v\nb: 1\n"),
        ("a: !t # x\n  - 1\n", "!t # x\n- 2", "a: !t # x\n  - 2\n"),
        ("a: | # x\n  y\nb: 1\n", "| # x\n  z\n", "a: | # x\n  z\nb: 1\n"),
        (
            "a:\n      b: 1\n      # v\n",
            "b: 1\n# v",
            "a:\n      b: 1\n      # v\n",
        ),
        ("a: [1,\n        2]\n", "[1,\n2]", "a: [1,\n        2]\n"),
        // these comments say something else or belong to b
        ("a: 1 # x\nb: 1\n", "- 1 # y", "a: # x\n  - 1 # y\nb: 1\n"),
        (
            "a:\n  - 1 # x\nb: 1\n",
            "# u\n- 1 # y",
            "a: # x\n  # u\n  - 1 # y\nb: 1\n",
        ),
        ("a: 1\n# v\nb: 1\n", "1\n# v", "a: 1\n  # v\n# v\nb: 1\n"),
        ("a: # u\n  - 1\n", "# u\n- 1", "a: # u\n  # u\n  - 1\n"),
    ] {
        assert_eq!(set(text, "a", value, ReadAs::Yaml), expected, "{text:?} with {value:?}");
        assert_eq!(set(expected, "a", value, ReadAs::Yaml), expected, "twice, {value:?}");
    }
}

/// libyaml and PyYAML take such a tab as indentation, also in brackets.
#[test]
fn a_word_never_stands_before_a_tab_that_programs_refuse() {
    let nested = "a: {\n\t\"b\": 1,\n\t\"c\": \"x\"\n\t}\n";
    for (text, path, value, expected) in [
        (nested, "a.c", "7", "a: {\n\t\"b\": 1,\n\t\"c\": 7,\n\t}\n"),
        (nested, "a.c", "\"7\"", "a: {\n\t\"b\": 1,\n\t\"c\": \"7\"\n\t}\n"),
        (nested, "a.d", "7", "a: {\n\t\"b\": 1,\n\t\"c\": \"x\",\n\td: 7,\n\t}\n"),
        ("a: [\n\t# c\n\t]\n", "a[+]", "7", "a: [\n\t# c\n\t7,\n\t]\n"),
        ("- {a: b}\n", "[0].a", "x\n\ty", "- {a: x\n  y}\n"),
        ("- {a: b}\n", "[0].c", "[x\n\t]", "- {a: b, c: [x\n  ]}\n"),
        // outside of a block the tab is no indentation
        ("{\n\t\"b\": \"x\"\n\t}\n", "b", "7", "{\n\t\"b\": 7\n\t}\n"),
        (
            "a: {\n\t\"b\": \"x\"\n\t, c: 1}\n",
            "a.b",
            "7",
            "a.b cannot be set: after this text many programs refuse the tab on the next line",
        ),
        ("- a\t# c\n- b\n", "[0]", "x: 1", "- # c\n  x: 1\n- b\n"),
        ("? a\n: b\t# c\n", "a", "x: 1", "? a\n: # c\n  x: 1\n"),
        ("a: b\t# c\n", "a", "x: 1", "a:\t# c\n  x: 1\n"),
    ] {
        assert_eq!(set(text, path, value, ReadAs::Yaml), expected, "{text:?} {value:?}");
    }
}

#[test]
fn other_programs_read_the_same_text() {
    for (text, path, value, expected) in [
        // a last line of blanks counts only for some programs
        ("- a", "[+]", "b\n ", "- a\n- |-\n  b\n   \n"),
        ("- a", "[+]", "b\nc", "- a\n- |-\n  b\n  c"),
        ("a: 'x'\n", "a", "y\u{FFFF}", "a: \"y\\uFFFF\"\n"),
        ("a: 'x'\n", "a", "y\u{9F}", "a: \"y\\x9F\"\n"),
        ("{\"a\": \"x\"}\n", "a", "y\u{FFFE}", "{\"a\": \"y\\ufffe\"}\n"),
        // the question mark belongs to the comment
        ("{#?\na\nb}", "\"a b\"", "1", "{#?\n? a\nb : \"1\"}"),
    ] {
        assert_eq!(set(text, path, value, ReadAs::Text), expected, "{text:?} {value:?}");
    }
}

#[test]
fn an_alias_stays_if_its_anchor_gets_the_same_value() {
    let place = |path: &str| (0, path.parse::<Path>().unwrap());
    for (text, steps, expected, kept) in [
        (
            "a: &x one # 1\nb: *x # 2\nc: *x\n",
            vec![("a", "two"), ("b", "two")],
            "a: &x two # 1\nb: *x # 2\nc: *x\n",
            vec!["b"],
        ),
        (
            "a: &x one\nb: *x\n",
            vec![("b", "two"), ("a", "two")],
            "a: &x two\nb: *x\n",
            vec!["b"],
        ),
        (
            "a: &x 'one'\nb: *x\nc: [*x, *x]\n",
            vec![("a", "3.10"), ("b", "3.10"), ("c[1]", "3.10")],
            "a: &x '3.10'\nb: *x\nc: [*x, *x]\n",
            vec!["b", "c[1]"],
        ),
        // also over several lines
        (
            "a: &x one\nb: # 1\n\n  # 2\n  *x # 3\nl:\n  -\n    *x\n",
            vec![("b", "two"), ("a", "two"), ("l[0]", "two")],
            "a: &x two\nb: # 1\n\n  # 2\n  *x # 3\nl:\n  -\n    *x\n",
            vec!["b", "l[0]"],
        ),
        // each alias has its own anchor
        (
            "a: &x one\nb: *x\nc: &x one\nd: *x\n",
            vec![("d", "two"), ("b", "two"), ("c", "two")],
            "a: &x one\nb: two\nc: &x two\nd: *x\n",
            vec!["d"],
        ),
        (
            "a: &x one\nb: 1\nc: *x\nd: &y 1\ne: *y\n",
            vec![("c", "two"), ("b", "&x 2"), ("a", "two"), ("e", "2"), ("d", "2")],
            "a: &x two\nb: &x 2\nc: two\nd: &y 2\ne: *y\n",
            vec!["e"],
        ),
        ("a: &x one\nb: *x\n", vec![("b", "one")], "a: &x one\nb: one\n", vec![]),
        (
            "a: &x one\nb: *x\n",
            vec![("a", "two"), ("b", "three")],
            "a: &x two\nb: three\n",
            vec![],
        ),
        (
            "a: &x 1\nb: *x\n",
            vec![("a", "2"), ("b", "'2'")],
            "a: &x 2\nb: '2'\n",
            vec![],
        ),
    ] {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        for (path, value) in &steps {
            editor
                .set(0, &path.parse().unwrap(), value, SetOptions::default())
                .unwrap();
        }
        let kept: Vec<_> = kept.into_iter().map(place).collect();
        assert_eq!(editor.keep_aliases(), kept, "{text:?} {steps:?}");
        let changed = editor.finish().unwrap();
        assert_eq!(changed.text, expected);
        assert_eq!(changed.changes.len(), steps.len() - kept.len());
    }
}

fn without_document(text: &str, number: usize) -> Result<Changed> {
    let tree = parse(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor.delete_document(number)?;
    editor.finish()
}

#[test]
fn an_alias_goes_if_it_would_not_have_the_wanted_value() {
    let as_yaml = SetOptions {
        read_as: ReadAs::Yaml,
        creates_path: false,
    };
    let near = "a: &x one\nb: 1\nc: *x\n";
    let both = "a: &x one\nc: *x\n";
    for (text, steps, expected) in [
        // another anchor of this name comes between the two
        (
            near,
            vec![("c", "two"), ("b", "&x 2"), ("a", "two")],
            "a: &x two\nb: &x 2\nc: two\n",
        ),
        (
            near,
            vec![("a", "two"), ("c", "two"), ("b", "&x 2")],
            "a: &x two\nb: &x 2\nc: two\n",
        ),
        (
            "a: &x one\nm:\n  k: 1\nc: *x\n",
            vec![("a", "two"), ("c", "two"), ("m.new", "&x 2")],
            "a: &x two\nm:\n  k: 1\n  new: &x 2\nc: two\n",
        ),
        // without x, only the first anchor is there
        (
            "d: &x uno\n{{- if .x }}\na: &x one\n{{- end }}\nc: *x\n",
            vec![("a", "two"), ("c", "two")],
            "d: &x uno\n{{- if .x }}\na: &x two\n{{- end }}\nc: two\n",
        ),
        // many programs read only one of them as false
        (both, vec![("a", "no"), ("c", "'no'")], "a: &x no\nc: 'no'\n"),
        (both, vec![("a", "two"), ("c", "&y two")], "a: &x two\nc: &y two\n"),
        (
            both,
            vec![("a", "two"), ("c", "two # new")],
            "a: &x two\nc: two # new\n",
        ),
        (both, vec![("a", "two"), ("c", "two"), ("a", "3")], "a: &x 3\nc: two\n"),
    ] {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        for (path, value) in &steps {
            editor.set(0, &path.parse().unwrap(), value, as_yaml).unwrap();
        }
        assert_eq!(editor.keep_aliases(), [], "{steps:?}");
        let changed = editor.finish().unwrap();
        assert_eq!(changed.text, expected);
        assert_eq!(changed.changes.len(), steps.len());
    }
    let tree = parse(near);
    let mut editor = Editor::new(&tree).unwrap();
    let set = [(0, "a".parse().unwrap()), (0, "c".parse().unwrap())];
    editor.set_in_documents(&set, "two", as_yaml).unwrap();
    editor.delete(0, &"b".parse().unwrap()).unwrap();
    assert_eq!(editor.keep_aliases(), [], "the steps cannot be made again");
    assert_eq!(editor.text(), "a: &x two\nc: two\n");
}

#[test]
fn a_whole_document_is_deleted() {
    let text = "# top\na: 1\n---\n# two\nb: 2\n---\nc: 3\n";
    let delete = |text: &str, number| without_document(text, number).map(|changed| changed.text);
    assert_eq!(delete(text, 1).unwrap(), "# top\na: 1\n---\nc: 3\n");
    assert_eq!(delete(text, 2).unwrap(), "# top\na: 1\n---\n# two\nb: 2\n");
    for (text, expected) in [
        ("# lic\n\n# one\na: 1 # x\n---\nb: 2\n", "# lic\n\n---\nb: 2\n"),
        ("# top\na: 1\n---\nb: 2\n", "# top\n---\nb: 2\n"),
        (
            "# lic\n---\n# one\na: 1\n---\n# two\nb: 2\n",
            "# lic\n---\n# two\nb: 2\n",
        ),
        ("a: 1\n---\nb: 2\n", "b: 2\n"),
        ("%YAML 1.2\n---\na: 1\n---\nb: 2\n", "---\nb: 2\n"),
        ("# lic\r\n\r\na: 1\r\n---\r\nb: 2", "# lic\r\n\r\n---\r\nb: 2"),
    ] {
        assert_eq!(delete(text, 0).unwrap(), expected, "{text:?}");
    }
    assert_eq!(delete("a: 1\n", 0).unwrap_err().code, "only-document");
    let template = "{{- if .x }}\na: 1\n---\nb: 2\n{{- end }}\n";
    let tree = crate::parse_with(
        template,
        crate::Options {
            templates: crate::Templates::Always,
            ..crate::Options::default()
        },
    );
    let mut editor = Editor::new(&tree).unwrap();
    assert_eq!(editor.delete_document(0).unwrap_err().code, "template-action");
}

#[test]
fn no_line_is_added_for_a_deleted_document() {
    for (text, number, expected) in [
        (
            "a: |+\n  x\n\n---\nb: 1\n...\n---\nc: 1\n",
            1,
            "a: |+\n  x\n\n---\nc: 1\n",
        ),
        ("a: 1\n---\nb: 1\n...\n---\nc: 1\n", 1, "a: 1\n---\nc: 1\n"),
        (
            "a: 1\r\n---\r\nb: 1\r\n... # b\r\n---\r\nc: 1",
            1,
            "a: 1\r\n---\r\nc: 1",
        ),
        ("a: 1\n...\n---\nb: 2", 1, "a: 1\n...\n"),
        ("a: 1\n...\n---\nb: 2\n---\nc: 3", 1, "a: 1\n...\n---\nc: 3"),
        ("\u{FEFF}a: 1\n---\nb: 2\n", 0, "\u{FEFF}b: 2\n"),
        ("\u{FEFF}a: 1\n---\nb: 2\n", 1, "\u{FEFF}a: 1\n"),
        ("a: 1\n---\n\n\nb: 2\n", 0, "\n\nb: 2\n"),
        // the ... stays if the text above would get the empty line, or two documents would be one
        (
            "a: |+\n  x\n\n---\nb: 1\n...\n\n---\nc: 1\n",
            1,
            "a: |+\n  x\n\n...\n\n---\nc: 1\n",
        ),
        (
            "a: |\n  x\n---\nb: 1\n...\n\n---\nc: 1\n",
            1,
            "a: |\n  x\n\n---\nc: 1\n",
        ),
        ("a: 1\n---\nb: 1\n...\nc: 1\n", 1, "a: 1\n...\nc: 1\n"),
    ] {
        assert_eq!(without_document(text, number).unwrap().text, expected, "{text:?}");
    }
}

#[test]
fn a_comment_at_the_top_stays_without_the_first_document() {
    const STAYS: &str = "the comment at the top stays, because it can be about the whole file";
    const GOES: &str = "this comment goes too, because it was in the document: # ";
    for (text, expected, note) in [
        ("---\n# lic\n\na: 1\n---\nb: 2\n", "---\n# lic\n\nb: 2\n", ""),
        ("--- # lic\n\na: 1\n---\nb: 2\n", "--- # lic\n\nb: 2\n", ""),
        // the first --- goes if the second one has to stay
        ("---\n# lic\n\na: 1\n--- # b\nb: 2\n", "# lic\n\n--- # b\nb: 2\n", ""),
        ("--- # lic\n\na: 1\n--- # b\nb: 2\n", "# lic\n\n--- # b\nb: 2\n", ""),
        (
            "---\n# lic\n\na: 1\n...\n%YAML 1.2\n---\nb: 2\n",
            "# lic\n\n%YAML 1.2\n---\nb: 2\n",
            "",
        ),
        ("---\n# lic\n\na: 1\n...\nb: 2\n", "---\n# lic\n\nb: 2\n", ""),
        ("# lic\n\n%YAML 1.2\n---\na: 1\n---\nb: 2\n", "# lic\n\n---\nb: 2\n", ""),
        ("%YAML 1.2\n---\n# lic\n\na: 1\n---\nb: 2\n", "---\n# lic\n\nb: 2\n", ""),
        (
            "# lic\n\n---\na: 1\n...\n%YAML 1.2\n---\nb: 2\n",
            "# lic\n\n%YAML 1.2\n---\nb: 2\n",
            "",
        ),
        ("# lic\n\na: 1\n...\nb: 2\n", "# lic\n\nb: 2\n", ""),
        ("# lic\n\n# a\na: 1\n...\nb: 2\n", "# lic\n\nb: 2\n", ""),
        ("---\n# lic\na: 1\n---\n# b\nb: 2\n", "---\n# lic\n# b\nb: 2\n", STAYS),
        ("---\n# lic\n---\nb: 2\n", "---\n# lic\nb: 2\n", STAYS),
        (
            "# lic\n\n# a\n---\na: 1\n---\nb: 2\n",
            "# lic\n\n---\nb: 2\n",
            &format!("{GOES}a"),
        ),
        (
            "# lic\n\n---\n# a\n\n---\nb: 2\n",
            "# lic\n\n---\nb: 2\n",
            &format!("{GOES}a"),
        ),
        (
            "%YAML 1.2 # lic\n---\na: 1\n---\nb: 2\n",
            "---\nb: 2\n",
            &format!("{GOES}lic"),
        ),
        (
            "--- !!map\n# lic\n\na: 1\n---\nb: 2\n",
            "---\nb: 2\n",
            &format!("{GOES}lic"),
        ),
    ] {
        let changed = without_document(text, 0).unwrap();
        let notes: Vec<_> = changed.notes.iter().map(|note| note.message.as_str()).collect();
        assert_eq!(
            (changed.text.as_str(), notes.concat().as_str()),
            (expected, note),
            "{text:?}"
        );
    }
}

#[test]
fn a_note_for_each_of_many_aliases_is_fast() {
    let start = std::time::Instant::now();
    let text = format!("a: &x 1\nl:\n{}", "  - *x\n".repeat(20_000));
    let changed = set_with(&text, "a", "2", SetOptions::default()).unwrap();
    assert_eq!(changed.text, text.replace('1', "2"));
    assert_eq!(changed.notes.len(), 20_000);
    assert_eq!(changed.notes.last().unwrap().place.unwrap().line, 20_002);
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// Everything that was read, without the name of the file.
fn all_of(tree: &Tree) -> String {
    let Tree {
        tokens,
        nodes,
        documents,
        problems,
        remarks,
        syntax,
        ..
    } = tree;
    format!("{syntax:?} {tokens:?} {nodes:?} {documents:?} {problems:?} {remarks:?}")
}

/// An editor takes over the tree that it gets, however that was read.
#[test]
fn a_second_reading_gives_the_same_tree() {
    for (json, text) in [
        (
            Json::IfClear,
            "%YAML 1.2\n---\na: &x [1, 'b'] # c\nb: *x\n...\n---\nc: |\n  d\n",
        ),
        (Json::IfClear, "a: \"b\"#c\n? d\n: - 1\n!x e: f\n"),
        (Json::IfClear, "{\n  // a\n  \"b\": 1,\n}\n"),
        (Json::IfClear, "{{ if x }}\na: 1\n{{ else }}\na: {{ .b }}\n{{ end }}\n"),
        (Json::IfClear, "{{ define \"x\" }}\n  a: [\n{{ end }}\nb: 1\n"),
        (Json::Never, "{a: 1, \"b\": [2] }\n"),
        (Json::Plain, "{\"a\": [1, 2.5e3], \"b\": null}"),
        (Json::Expected, "\u{FEFF}{\"a\": 1 /* b */, \"c\": [], }\r\n"),
        (Json::WithComments, "// a\n[1, 2, ] // b"),
        (Json::Json5, "{a: 0xFF, 'b': .5, c: 'd'}\n"),
        (Json::Lines, "{\"a\": 1}\n\n[2]\n3\n"),
        (Json::Expected, "{\"a\": 1}\n{\"a\": 2}\n"),
    ] {
        let tree = parse_as(text, json).valid().unwrap();
        assert_eq!(all_of(&tree), all_of(&read_again(text, tree.syntax)), "{text}");
    }
}

#[test]
fn a_text_is_read_again_only_if_it_is_new() {
    let tree = parse("a: 1\nb: 2\n");
    let mut editor = Editor::new(&tree).unwrap();
    assert!(matches!(editor.tree(), Cow::Borrowed(_)));
    editor
        .set(0, &"b".parse().unwrap(), "2", SetOptions::default())
        .unwrap();
    assert!(matches!(editor.tree(), Cow::Borrowed(_)));
    editor
        .set(0, &"b".parse().unwrap(), "3", SetOptions::default())
        .unwrap();
    let after = editor.tree();
    assert!(matches!(after, Cow::Owned(_)));
    assert_eq!(after.text(), "a: 1\nb: 3\n");
}
