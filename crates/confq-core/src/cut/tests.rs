use super::*;
use crate::parse;

fn cut(text: &str, path: &str) -> Result<Cut<'static>> {
    let tree = Box::leak(Box::new(
        parse(Box::leak(text.to_string().into_boxed_str())).valid().unwrap(),
    ));
    let places = Box::leak(Box::new(Places::new(tree)));
    let found = tree.find(0, &path.parse().unwrap()).unwrap();
    Cutter::new(places).found(0, &found)
}

#[test]
fn parts_stand_on_their_own() {
    for (name, text, path, expected) in [
        ("map", "a:\n  b: 1\n  c:\n    - 2\nd: 3\n", "a", "b: 1\nc:\n  - 2\n"),
        ("nested path", "a:\n  b:\n    c: 1\n  d: 2\n", "a.b", "c: 1\n"),
        ("single value", "a: 1.10\nb: 2\n", "a", "1.10\n"),
        ("dots below a comment", "# c\na: ...\n", "a", "# c\n ...\n"),
        ("dashes below a comment", "- 1\n# c\n- --- x\n", "[1]", "# c\n --- x\n"),
        ("last above three dots", "a: 1\n...\n\n# c\n", "a", "1\n# c\n"),
        (
            "text above three dots",
            "a: |\n  x\n...\n  # c\n    # d\n # e\n",
            "a",
            "|\n  x\n# c\n  # d\n# e\n",
        ),
        (
            "list without indentation",
            "a:\n- x: 1\n  y: 2\n- z\nb: 1\n",
            "a",
            "- x: 1\n  y: 2\n- z\n",
        ),
        ("item of a list", "- a: 1\n  b: 2\n- c\n", "[0]", "a: 1\nb: 2\n"),
        ("item after a wide dash", "-   a: 1\n    b: 2\n", "[0]", "a: 1\nb: 2\n"),
        ("list in a list", "- - 1\n  - 2\n- 3\n", "[0]", "- 1\n- 2\n"),
        (
            "literal",
            "a:\n  b: |\n    one\n      two\n\n    three\n  c: 1\n",
            "a.b",
            "|\n  one\n    two\n\n  three\n",
        ),
        ("literal strip", "a: |-\n  x\n\nb: 1\n", "a", "|-\n  x\n"),
        ("literal keep", "a: |+\n  x\n\n\nb: 1\n", "a", "|+\n  x\n\n\n"),
        (
            "folded",
            "a: >\n  one\n  two\n\n  three\nb: 1\n",
            "a",
            ">\n  one\n  two\n\n  three\n",
        ),
        (
            "indentation number",
            "a:\n  b: |2\n      deep\n    normal\n",
            "a.b",
            "|2\n    deep\n  normal\n",
        ),
        (
            "number and keep",
            "a:\n  b: |1+\n     x\n\nc: 1\n",
            "a.b",
            "|1+\n   x\n\n",
        ),
        (
            "number in a map",
            "a:\n  b:\n    c: |2\n        x\n",
            "a",
            "b:\n  c: |2\n      x\n",
        ),
        ("literal in a list", "a:\n  - |\n    x\n  - y\n", "a[0]", "|\n  x\n"),
        (
            "literal with a comment",
            "a: | # why\n  # no comment\n  x\n",
            "a",
            "| # why\n  # no comment\n  x\n",
        ),
        (
            "literal with white space",
            "a:\n  b: |\n    x\n       \n    y\n",
            "a.b",
            "|\n  x\n     \n  y\n",
        ),
        ("literal with a tab", "a:\n  b: |\n    \tx\n", "a.b", "|\n  \tx\n"),
        ("empty literal", "a: |\nb: 1\n", "a", "|\n"),
        (
            "comment below an empty literal",
            "a: | # one\n# two\n\nb: 1\n",
            "a",
            "# two\n| # one\n",
        ),
        ("tab after a tag", "{a: !x\n\tb}\n", "a", "!x\nb\n"),
        ("tab before a dash", "{a: !x\n\t--- b}\n", "a", "!x\n --- b\n"),
        (
            "plain over lines",
            "a:\n  b: one\n    two\n\n    three\n",
            "a.b",
            "one\ntwo\n\nthree\n",
        ),
        (
            "single quotes over lines",
            "a: 'it''s\n  two\n\n  lines'\n",
            "a",
            "'it''s\ntwo\n\nlines'\n",
        ),
        (
            "double quotes over lines",
            "a: \"one \\\n  two\\n\n  three\"\n",
            "a",
            "\"one \\\ntwo\\n\nthree\"\n",
        ),
        (
            "mark in quotes",
            "a:\n  b: \"x\n  --- y\n  ...\"\n",
            "a",
            "b: \"x\n --- y\n...\"\n",
        ),
        ("dots as a value", "a: ...\nb: 1\n", "a", " ...\n"),
        (
            "byte order mark in quotes",
            "a:\n  b: \"x\n  \u{FEFF}y\" # c\n",
            "a",
            "b: \"x\n\u{FEFF}y\" # c\n",
        ),
        ("flow map", "a: {b: 1, 'c': [2, 3]}\n", "a", "{b: 1, 'c': [2, 3]}\n"),
        (
            "flow over lines",
            "a:\n  b: {\n    x: 1,\n    y: 2\n  }\n",
            "a.b",
            "{\n  x: 1,\n  y: 2\n}\n",
        ),
        ("inside a flow map", "a: {b: {c: 1}, d: \"e\"}\n", "a.b", "{c: 1}\n"),
        ("inside a flow list", "[a, {b: 1}, c: 2]\n", "[2]", "c: 2\n"),
        (
            "json",
            "{\n  \"a\": {\n    \"b\": [1,\n      2]\n  },\n  \"c\": null\n}\n",
            "a",
            "{\n  \"b\": [1,\n    2]\n}\n",
        ),
        (
            "comment above",
            "# for a\na:\n  b: 1\n# for c\nc: 2\n",
            "a",
            "# for a\nb: 1\n",
        ),
        (
            "comment above the next key",
            "# for a\na:\n  b: 1\n# for c\nc: 2\n",
            "c",
            "# for c\n2\n",
        ),
        (
            "comment beside the key",
            "a: # beside\n  # first\n  b: 1 # one\n",
            "a",
            "# beside\n# first\nb: 1 # one\n",
        ),
        ("comment beside a value", "a: 80 # http\nb: 1\n", "a", "80 # http\n"),
        (
            "comment below",
            "a:\n  b: 1\n  # below\n\n  # and more\nc: 2\n",
            "a",
            "b: 1\n# below\n\n# and more\n",
        ),
        (
            "comment in the first column",
            "a:\n  b: 1\n# about a\n\nc: 2\n",
            "a",
            "b: 1\n# about a\n",
        ),
        (
            "section comment",
            "a:\n  b: 1\n\n# Section\n\n# about c\nc: 2\n",
            "c",
            "# Section\n\n# about c\n2\n",
        ),
        (
            "comment at the beginning",
            "# licence\n\na: 1\n",
            "a",
            "# licence\n\n1\n",
        ),
        (
            "comment at the end",
            "a: 1\nb:\n  c: 1\n\n# the end\n",
            "b",
            "c: 1\n\n# the end\n",
        ),
        (
            "only comments",
            "a:\n  # b: 1\n  #   c: 2\nd: 1\n",
            "a",
            "# b: 1\n#   c: 2\n",
        ),
        ("comment in a list", "- a # one\n# two\n- b\n", "[1]", "# two\nb\n"),
        (
            "comment in a flow map",
            "a: {\n  # about b\n  b: 1, # one\n  c: 2 # two\n}\n",
            "a.b",
            "# about b\n1\n# one\n",
        ),
        (
            "blank lines",
            "a:\n\n  b: 1\n\n  c: 2\n\n\nd: 1\n",
            "a",
            "b: 1\n\nc: 2\n",
        ),
        (
            "windows line endings",
            "a:\r\n  b: |\r\n    x\r\n  # c\r\nd: 1\r\n",
            "a",
            "b: |\r\n  x\r\n# c\r\n",
        ),
        (
            "two kinds of line breaks",
            "a:\n  b: x\r  \n    y\n",
            "a",
            "b: x\r \n  y\n",
        ),
        ("byte order mark", "\u{FEFF}a:\n  b: 1\n", "a", "b: 1\n"),
        ("no line break at the end", "a:\n  b: 1", "a", "b: 1\n"),
        ("literal without a line break", "a:\n  b: |\n    x", "a", "b: |\n  x"),
        ("tab in front of a value", "a:\n \tb # c\nd: 1\n", "a", "b # c\n"),
        ("number as key", "8080:\n  a: 1\ntrue: 2\n", "8080", "a: 1\n"),
        ("question mark", "? a\n: b: 1\n  c: 2\n? d\n", "a", "b: 1\nc: 2\n"),
        ("question mark without a value", "? a\n? d # e\n", "d", "# e\n"),
        ("empty value", "a:\nb: 1\n", "a", ""),
        ("null", "a: ~\nb: null\n", "a", "~\n"),
        ("tag", "a: !custom\n  b: 1\nc: !!str 5\n", "a", "!custom\nb: 1\n"),
        (
            "umlauts",
            "größe:\n  ä: \"ö 🎉\" # ü\n  日本: 語\n",
            "größe",
            "ä: \"ö 🎉\" # ü\n日本: 語\n",
        ),
        (
            "anchor in the same part",
            "a:\n  x: &x 1\n  y: *x\n",
            "a",
            "x: &x 1\ny: *x\n",
        ),
        ("anchor of the part", "a: &a\n  x: 1\nb: 2\n", "a", "&a\nx: 1\n"),
        (
            "tag line",
            "%TAG !e! tag:example.com,2000:\n---\na:\n  b: !e!x 1\n  c: !e!y {d: 1}\n",
            "a",
            "b: !<tag:example.com,2000:x> 1\nc: !<tag:example.com,2000:y> {d: 1}\n",
        ),
    ] {
        let part = cut(text, path).unwrap_or_else(|problem| panic!("{name}: {problem}"));
        assert_eq!(part.text, expected, "{name}");
        assert!(part.notes.is_empty(), "{name}");
    }
}

#[test]
fn aliases_to_other_parts_are_written_out() {
    for (name, text, path, expected) in [
        (
            "merge key",
            "base: &base\n  # one\n  a: 1\n  b: [2]\ndev:\n  <<: *base # merged\n  c: 3\n",
            "dev",
            "<<: # merged\n  a: 1\n  b: [2]\nc: 3\n",
        ),
        (
            "two merge keys",
            "x: &x {a: 1}\ny: &y\n  b: 2\nz:\n  <<: [*x, *y]\n",
            "z",
            "<<: [{a: 1}, {b: 2}]\n",
        ),
        ("whole value", "a: &a\n  b: 1\nc: *a\n", "c", "b: 1\n"),
        ("tab after its tag", "{a: &x !x\n\tb, c: *x}\n", "c", "!x\nb\n"),
        (
            "single value",
            "a: &a 'x y'\nc:\n  - *a\n  - *a\n",
            "c",
            "- 'x y'\n- 'x y'\n",
        ),
        (
            "list item",
            "a: &a\n  b: 1\n  c: 2\nd:\n  - *a\n",
            "d",
            "- b: 1\n  c: 2\n",
        ),
        (
            "anchor inside an anchor",
            "a: &a\n  b: &b\n    c: 1\n  d: *b\ne:\n  f: *a\n",
            "e",
            "f:\n  b:\n    c: 1\n  d:\n    c: 1\n",
        ),
        (
            "literal",
            "a: &a |\n  x\n  y\nb:\n  c: *a\n  d: 1\n",
            "b",
            "c: |\n  x\n  y\nd: 1\n",
        ),
        ("key", "a: &a x\nb:\n  *a : 1\n", "b", "x : 1\n"),
        (
            "same name later",
            "a: &a 1\nb:\n  x: *a\n  y: &a 2\n  z: *a\n",
            "b",
            "x: 1\ny: &a 2\nz: *a\n",
        ),
        (
            "empty key in brackets",
            "a: &a\n  : 1\nb:\n  - [*a]\n",
            "b",
            "- [{null: 1}]\n",
        ),
        (
            "empty keys with an anchor",
            "a: &a\n  -\n    &x : 1\n  - ? &y\nb:\n  c: *a\n",
            "b",
            "c:\n  -\n    null : 1\n  - ? null\n",
        ),
        (
            "empty item with an anchor",
            "a: &a [&x , 1]\nb:\n  c: *a\n",
            "b",
            "c: [null , 1]\n",
        ),
        ("inside braces", "a: &a \"x, y\"\nb: {c: *a}\n", "b", "{c: \"x, y\"}\n"),
        (
            "text that braces would split",
            "a: &a x, y\nb: {c: *a}\n",
            "b",
            "{c: \"x, y\"}\n",
        ),
        (
            "comment beside an anchor",
            "a: &a # why\n  b: &c # too\n    d: 1\ne:\n  f: *a\n",
            "e",
            "f:\n  b:\n    d: 1\n",
        ),
        ("only an anchor as the whole value", "a: &a\nb: *a\n", "b", ""),
        (
            "only an anchor",
            "a: &a # why\nb:\n  - *a\n  - c: *a\n",
            "b",
            "-\n- c:\n",
        ),
        (
            "comment that ends a text",
            "a: &a\n  b: |+\n    x\n\n  # one\n\n # two\n\n\n  c: |+\n\n  # three\n\n  d: 1\ne: *a # four\n",
            "e",
            "b: |+\n  x\n\nc: |+\n\nd: 1\n# four\n",
        ),
        (
            "text of empty lines beside a comment",
            "a: &a |+\n\n\nb: *a # c\n",
            "b",
            "|+ # c\n\n\n",
        ),
        (
            "words that some programs read",
            "a: &a\n  on: Off\n  time: 12:30:00\nb: {c: *a}\n",
            "b",
            "{c: {on: Off, time: 12:30:00}}\n",
        ),
    ] {
        let part = cut(text, path).unwrap_or_else(|problem| panic!("{name}: {problem}"));
        assert_eq!(part.text, expected, "{name}");
        assert!(part.notes[0].message.contains("written out in full"), "{name}");
    }
}

#[test]
fn exploding_aliases_are_refused_at_once() {
    let mut text = String::from("a0: &a0 [lol, lol, lol]\n");
    for level in 1..200 {
        text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}, *a{0}]\n", level - 1));
    }
    assert_eq!(cut(&text, "a199").unwrap_err().code, "too-large");
    let tree = parse(&text);
    let problem = tree.get(0, &"a199".parse().unwrap()).unwrap_err();
    // the first anchor that is too much, and not another one each time
    assert_eq!((problem.code, problem.place.unwrap().line), ("too-large", 13));
    let mut chain = String::from("a0: &a0 [1]\n");
    for level in 1..500 {
        chain.push_str(&format!("a{level}: &a{level} [*a{}]\n", level - 1));
    }
    assert_eq!(cut(&chain, "a499").unwrap().text.matches('[').count(), 500);
    assert_eq!(cut("a: &a\n  b: *a\nc: *a\n", "c").unwrap_err().code, "endless-alias");
    assert_eq!(cut("a: &a\n  b: *a\nc: 1\n", "a").unwrap().text, "&a\nb: *a\n");
}

#[test]
fn documents_stand_on_their_own() {
    for (text, expected) in [
        ("a: 1\n---\nb: 2\n", vec!["a: 1\n", "b: 2\n"]),
        (
            "# head\n---\n# one\na: 1\n# end of one\n--- # two\nb: 2\n...\n# three\n---\nc: 3\n",
            vec![
                "# head\n# one\na: 1\n# end of one\n",
                "# two\nb: 2\n",
                "# three\nc: 3\n",
            ],
        ),
        ("---\n---\na: 1\n---\n", vec!["", "a: 1\n", ""]),
        ("a: 1\n---\n# nothing\n", vec!["a: 1\n", "# nothing\n"]),
        ("--- |\n  x\n--- 'y'\n", vec!["|\n  x\n", "'y'\n"]),
        (
            "  a: 1\n  b: 2\n---\n  # c\n  c: 3\n",
            vec!["  a: 1\n  b: 2\n", "  # c\n  c: 3\n"],
        ),
        ("\n\tx\n\n# c\n", vec!["x\n\n# c\n"]),
        ("--- |+\n  x\n\n---\na\n", vec!["|+\n  x\n\n", "a\n"]),
        ("a\n---\nb: |\n  x\n...\n  # c\n", vec!["a\n", "b: |\n  x\n# c\n"]),
        (
            "%TAG !e! tag:e.com,2000:\n---\na: !e!b c\n...\n---\nd\n",
            vec!["%TAG !e! tag:e.com,2000:\n---\na: !e!b c\n", "d\n"],
        ),
        (
            "%YAML 1.2 # y\n---\n...\n---\nb: 2\n",
            vec!["%YAML 1.2 # y\n---\n", "b: 2\n"],
        ),
        // below such a text the comment would become a part of it
        ("|\n...\n# c\n", vec!["# c\n|\n"]),
        ("--- >\nx\n...\n# c\n", vec!["# c\n>\nx\n"]),
    ] {
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let mut cutter = Cutter::new(&places);
        let found: Vec<_> = (0..tree.documents().len())
            .map(|number| {
                cutter
                    .document(number)
                    .unwrap_or_else(|problem| panic!("{text:?}: {problem}"))
                    .text
            })
            .collect();
        assert_eq!(found, expected, "{text:?}");
    }
}

#[test]
fn values_are_shown_without_anchors() {
    let text = "a: &a\n  x: 'one' # c\n  y: [1, 2]\nb:\n  <<: *a\n  z: 3\nc: *a\nd: |\n  x\n   y\ne:\nf: &f\ng: *f\n";
    let tree = parse(text).valid().unwrap();
    for (path, expected, single) in [
        ("a.x", "'one'", Some("one")),
        ("a.y[1]", "2", Some("2")),
        ("a", "x: 'one' # c\ny: [1, 2]\n", None),
        ("b.x", "'one'", Some("one")),
        ("b.<<.x", "'one'", Some("one")),
        ("c.y", "[1, 2]", None),
        ("c", "x: 'one' # c\ny: [1, 2]\n", None),
        ("b", "<<:\n  x: 'one'\n  y: [1, 2]\nz: 3\n", None),
        ("d", "|\n  x\n   y\n", Some("x\n y\n")),
        ("e", "", Some("")),
        ("f", "", Some("")),
        ("g", "", Some("")),
    ] {
        let shown = tree
            .get(0, &path.parse().unwrap())
            .unwrap_or_else(|problem| panic!("{path}: {problem}"));
        assert_eq!(
            (shown.text.as_str(), shown.single.as_deref()),
            (expected, single),
            "{path}"
        );
    }
}

#[test]
fn the_values_of_many_documents_are_shown_quickly() {
    let start = std::time::Instant::now();
    let text = "---\nv: 1\n".repeat(100_000);
    let tree = parse(&text).valid().unwrap();
    let path = "v".parse().unwrap();
    for number in 0..100_000 {
        assert_eq!(tree.get(number, &path).unwrap().text, "1");
    }
    let seconds = start.elapsed().as_secs_f32();
    assert!(seconds < 15.0, "{seconds} seconds");
}
