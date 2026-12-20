//! The parser from outside: places, mistakes, templates and damaged texts.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use ymlio_core::{Kind, NodeId, Options, Problem, Style, Templates, Tree, parse, parse_with};

fn root(tree: &Tree) -> NodeId {
    tree.documents()[0].root.unwrap()
}

fn first(problems: &[Problem]) -> (&'static str, usize, usize) {
    let problem = problems.first().unwrap();
    let place = problem.place.unwrap();
    (problem.code, place.line, place.column)
}

#[test]
fn every_node_has_its_exact_place() {
    let tree = parse("a: &x !!map\n  b:   [1, 'it''s'] # c\nd: |-\n  text\n\n")
        .valid()
        .unwrap();
    let places: Vec<_> = tree
        .below(root(&tree))
        .map(|id| (tree.node(id).kind, tree.raw(tree.node(id).outer())))
        .collect();
    let expected = [
        (Kind::Map, "a: &x !!map\n  b:   [1, 'it''s'] # c\nd: |-\n  text\n"),
        (Kind::Scalar, "a"),
        (Kind::Map, "&x !!map\n  b:   [1, 'it''s']"),
        (Kind::Scalar, "b"),
        (Kind::List, "[1, 'it''s']"),
        (Kind::Scalar, "1"),
        (Kind::Scalar, "'it''s'"),
        (Kind::Scalar, "d"),
        (Kind::Scalar, "|-\n  text\n"),
    ];
    assert_eq!(places, expected);
}

#[test]
fn documents_know_their_marks() {
    let tree = parse("\u{FEFF}%YAML 1.2\n---\na: 1\n...\n# between\n---\n--- b\n")
        .valid()
        .unwrap();
    let marks: Vec<_> = tree
        .documents()
        .iter()
        .map(|one| (one.has_start_mark, one.has_end_mark, tree.raw(one.span)))
        .collect();
    assert_eq!(
        marks,
        [
            (true, true, "%YAML 1.2\n---\na: 1"),
            (true, false, "---"),
            (true, false, "--- b")
        ]
    );
    assert!(parse("").valid().unwrap().documents().is_empty());
}

#[test]
fn mistakes_are_shown_where_they_are() {
    for (text, code, line, column) in [
        ("a: [1, 2\n", "unclosed-bracket", 1, 4),
        ("a: [1 2, 3}\n", "wrong-bracket", 1, 11),
        ("a: [1,, 2]\n", "extra-comma", 1, 7),
        ("a: 'x\nb: 1\n", "unclosed-quote", 1, 4),
        ("a: \"x\nb: \"1\"\n", "unclosed-quote", 1, 4),
        ("a: \"\\q\"\n", "wrong-escape", 1, 5),
        ("a:\n  b: 1\n c: 2\n", "wrong-indentation", 3, 2),
        ("a:\n\tb: 1\n", "tab", 2, 1),
        ("a: b: c\n", "second-colon", 1, 5),
        ("a: 1\nb\nc: 2\n", "missing-colon", 2, 2),
        ("- a\nb: 1\n", "missing-dash", 2, 1),
        ("a: @x\n", "reserved-character", 1, 4),
        ("a: &x &y 1\n", "two-anchors", 1, 7),
        ("a: !e!x 1\n", "unknown-tag-prefix", 1, 4),
        ("a: | text\n", "text-after-block-mark", 1, 6),
        ("a: x\u{1}y\n", "control-character", 1, 5),
        ("%YAML 1.2\na: 1\n", "directive-without-document", 1, 1),
        ("%YAML 2.0\n---\n", "unknown-version", 1, 1),
        ("ä: ö\nü: [\n", "unclosed-bracket", 2, 4),
    ] {
        let tree = parse(text);
        assert_eq!(first(tree.problems()), (code, line, column), "{text:?}");
        assert!(tree.is_covered(), "{text:?}");
    }
}

#[test]
fn reading_goes_on_after_a_mistake() {
    let tree = parse("a: @x\nb: 'x' y\nc: 3\n\td: 4\ne: 5\n");
    let codes: Vec<_> = tree
        .problems()
        .iter()
        .map(|problem| (problem.code, problem.place.unwrap().line))
        .collect();
    assert_eq!(codes, [("reserved-character", 1), ("text-after-value", 2), ("tab", 4)]);
    let keys: Vec<_> = tree.entries(root(&tree)).map(|(key, _)| tree.value(key)).collect();
    assert_eq!(keys, ["a", "b", "c", "d", "e"]);
    let many = "a: [\n".repeat(50);
    let few = parse_with(
        &many,
        Options {
            most_problems: 3,
            ..Options::default()
        },
    );
    assert_eq!(few.problems().len(), 3);
    assert!(few.is_covered());
}

#[test]
fn what_only_the_rules_forbid_is_a_remark() {
    let text = "a:\n  b: [1,\n  2]\n";
    let tree = parse(text).valid().unwrap();
    assert_eq!(first(tree.remarks()), ("flow-indentation", 3, 3));
    let strict = parse_with(
        text,
        Options {
            is_strict: true,
            ..Options::default()
        },
    );
    assert_eq!(first(strict.problems()), ("flow-indentation", 3, 3));
}

const CHART: &str = "\
{{- if .Values.enabled }}
kind: {{ .Values.kind }}
metadata:
  {{- include \"labels\" . | nindent 2 }}
  name: web-{{ .Release.Name }} # why
  port: 80
data: |
  one
{{ if .x }}
  two
{{ end }}
{{- end }}
";

#[test]
fn templates_are_read_only_if_it_is_needed() {
    let tree = parse(CHART).valid().unwrap();
    assert!(tree.is_template() && tree.is_covered());
    let values: Vec<_> = tree
        .below(root(&tree))
        .filter(|id| tree.node(*id).kind == Kind::Scalar)
        .map(|id| (tree.value(id).into_owned(), tree.node(id).has_action))
        .collect();
    let expected = [
        ("kind", false),
        ("{{ .Values.kind }}", true),
        ("metadata", false),
        ("name", false),
        ("web-{{ .Release.Name }}", true),
        ("port", false),
        ("80", false),
        ("data", false),
        ("one\n{{ if .x }}\ntwo\n", true),
    ];
    assert_eq!(
        values,
        expected.map(|(value, has_action)| (value.to_string(), has_action))
    );

    assert!(
        !parse("a: \"{{ x }}\"\n").is_template(),
        "this is valid without a template"
    );
    for (text, is_template) in [
        ("if: ${{ contains(x, 'a: b') }}\n", false),
        ("a: \"{{ x }}\"\nb: c: d\n", false),
        ("{{ if x }}\na: 1\n{{ end }}\nb: c: d\n", true),
        ("{{ if x\na: 1\n", false),
    ] {
        let tree = parse(text);
        assert!(!tree.problems().is_empty(), "{text}");
        assert_eq!(tree.is_template(), is_template, "{text}");
    }
    let never = parse_with(
        CHART,
        Options {
            templates: Templates::Never,
            ..Options::default()
        },
    );
    assert!(!never.is_template() && !never.problems().is_empty());
    let always = parse_with(
        "a: 1\n",
        Options {
            templates: Templates::Always,
            ..Options::default()
        },
    );
    assert!(always.is_template() && always.problems().is_empty());
}

#[test]
fn an_action_behind_a_block_mark_is_no_ending() {
    let tree = parse("a: | {{- if .x }}\n  text\n").valid().unwrap();
    let (_, value) = tree.entries(root(&tree)).next().unwrap();
    assert_eq!(tree.value(value), "text\n");
}

#[test]
fn deep_nesting_is_no_problem() {
    const DEPTH: usize = 100_000;
    let flow = "[".repeat(DEPTH) + &"]".repeat(DEPTH);
    let block = "- ".repeat(DEPTH) + "x";
    for text in [flow, block] {
        let tree = parse(&text).valid().unwrap();
        assert_eq!(
            tree.below(root(&tree))
                .filter(|id| tree.node(*id).kind == Kind::List)
                .count(),
            DEPTH
        );
        assert_eq!(tree.anchors().unknown().len(), 0);
    }
    assert!(parse(&"[".repeat(DEPTH)).is_covered());
    assert!(parse(&"{a: ".repeat(DEPTH)).is_covered());
}

/// Every place has to fit, whatever the text looks like.
fn check_places(text: &str, options: Options) {
    let tree = parse_with(text, options);
    assert!(tree.is_covered(), "the tokens do not cover {text:?}");
    for problem in tree.problems().iter().chain(tree.remarks()) {
        assert!(
            text.is_char_boundary(problem.place.unwrap().offset),
            "{problem} in {text:?}"
        );
        assert!(!problem.message.is_empty());
    }
    for document in tree.documents() {
        let Some(root) = document.root else {
            assert!(!tree.problems().is_empty(), "a document without a value in {text:?}");
            continue;
        };
        for id in tree.below(root) {
            let node = tree.node(id);
            assert!(
                node.outer_start <= node.span.start && node.span.start <= node.span.end,
                "{node:?} in {text:?}"
            );
            assert!(
                text.get(node.outer().range()).is_some(),
                "{node:?} cuts a character in {text:?}"
            );
            if let (Some(parent), true) = (tree.parent(id), tree.problems().is_empty()) {
                assert!(
                    tree.node(parent).span.contains(node.outer()),
                    "{node:?} is outside of its parent in {text:?}"
                );
            }
            assert!(
                node.kind != Kind::Map || tree.children(id).count().is_multiple_of(2),
                "a key without a value in {text:?}"
            );
            assert!(node.style != Style::Empty || node.span.is_empty());
            let _ = (tree.value(id), tree.tag(id), tree.reading(id), tree.anchor(id));
        }
    }
}

#[test]
fn damaged_texts_keep_every_byte() {
    let text = "# ä\r\na: &x [1, {b: 'c'}, \"d\\n\"]\nb: !!str *x\n? - k\n: |+2 # c\n    t\n\n---\n- >-\n  f\n  g\n- {{ x }}\n{{- if y }}\n- z\n...\n";
    let pieces = [
        "\n", "\r", " ", "\t", ": ", "- ", "? ", "#", "[", "]", "{", "}", ",", "\"", "'", "|", ">", "&", "*", "!", "%",
        "---", "\n...\n", "\\", "{{", "}}", "{%", "ä", "\u{FEFF}", "\0", "\u{85}",
    ];
    let strict = Options {
        is_strict: true,
        ..Options::default()
    };
    let template = Options {
        templates: Templates::Always,
        ..Options::default()
    };
    for (at, _) in text.char_indices() {
        let (before, after) = text.split_at(at);
        let damaged = pieces.iter().map(|piece| format!("{before}{piece}{after}"));
        let shorter = [
            before.to_string(),
            after.to_string(),
            format!("{before}{}", after.chars().skip(1).collect::<String>()),
        ];
        for text in damaged.chain(shorter) {
            for options in [Options::default(), strict, template] {
                check_places(&text, options);
            }
        }
    }
}

#[test]
fn what_other_programs_read_differently_is_a_remark_in_both_modes() {
    for (text, code, line, column) in [
        ("a: b\u{85}c\n", "old-line-break", 1, 5),
        ("# c\u{2028}a: 1\n", "old-line-break", 1, 4),
        ("a: \"b\u{2029}\"\n", "old-line-break", 1, 6),
        ("a: &x.y 1\n", "unusual-anchor-name", 1, 4),
        ("- &ä 1\n- *ä\n", "unusual-anchor-name", 1, 3),
        ("[a, ?b]\n", "mark-in-brackets", 1, 5),
        ("{a: :b}\n", "mark-in-brackets", 1, 5),
        ("--- |\na\n", "text-without-indentation", 2, 1),
        ("[a, : b]\n", "empty-key-in-brackets", 1, 5),
        ("{:}\n", "empty-key-in-brackets", 1, 2),
        ("a\n...\n\u{FEFF}b\n", "late-byte-order-mark", 3, 1),
    ] {
        for is_strict in [false, true] {
            let options = Options {
                is_strict,
                ..Options::default()
            };
            let tree = parse_with(text, options).valid().unwrap();
            assert_eq!(first(tree.remarks()), (code, line, column), "{text:?}");
        }
    }
    for text in [
        "\u{FEFF}a: 1\n",
        ": b\n",
        "a: \"\\L\"\n",
        "a: &x-y_1 1\n",
        "a?: ?b\n",
        "[a?b]\n",
        "--- |\n a\n",
        "--- |\n",
    ] {
        assert_eq!(parse(text).valid().unwrap().remarks(), [], "{text:?}");
    }
}

#[test]
fn an_action_right_behind_a_key_stands_for_the_value() {
    let tree = parse("{{- if x }}\na:{{- y }}\nb: :{{- z }}\n{{- end }}\n")
        .valid()
        .unwrap();
    let nodes: Vec<_> = tree
        .below(root(&tree))
        .skip(1)
        .map(|id| {
            (
                tree.node(id).style,
                tree.value(id).into_owned(),
                tree.node(id).has_action,
            )
        })
        .collect();
    let expected = [
        (Style::Plain, "a", false),
        (Style::Empty, "", true),
        (Style::Plain, "b", false),
        (Style::Plain, ":{{- z }}", true),
    ];
    assert_eq!(
        nodes,
        expected.map(|(style, value, has)| (style, value.to_string(), has))
    );
}

#[test]
fn a_byte_order_mark_in_the_middle_is_a_mistake() {
    for (text, line, column) in [
        ("a: 1\n\u{FEFF}b: 2\n", 2, 1),
        ("---\n\u{FEFF}b: 2\n", 2, 1),
        ("a: b\u{FEFF}c\n", 1, 5),
        ("a: |\n  b\u{FEFF}c\n", 2, 4),
    ] {
        assert_eq!(
            first(parse(text).problems()),
            ("byte-order-mark", line, column),
            "{text:?}"
        );
    }
    for text in [
        "\u{FEFF}a: 1\n",
        "a: 1\n...\n\u{FEFF}---\nb: 2\n",
        "a: \"\u{FEFF}\" # \u{FEFF}\n",
    ] {
        assert_eq!(parse(text).problems(), [], "{text:?}");
    }
}

/// Found by the fuzzer: characters that Rust calls white, but that belong to a value.
#[test]
fn only_blanks_are_cut_off_after_a_mistake() {
    let tree = parse("a:\u{85}\n  b: 1\nc: \u{2028}\n  d: 2\n");
    assert!(!tree.problems().is_empty() && tree.is_covered());
    for id in tree.below(root(&tree)) {
        let node = tree.node(id);
        assert_eq!(node.span.is_empty(), node.style == Style::Empty, "{node:?}");
    }
}

#[test]
fn an_action_above_an_item_is_not_in_it() {
    let tree = parse("a:\n  {{- if x }}\n  - -u\n  - {{ y }}\n  {{- end }}\n  - z\n")
        .valid()
        .unwrap();
    let (_, list) = tree.entries(tree.documents()[0].root.unwrap()).next().unwrap();
    let found: Vec<_> = tree.children(list).map(|item| tree.node(item).has_action).collect();
    assert_eq!(found, [false, true, false]);
}
