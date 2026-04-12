//! A JSON file taken apart into `.json` files and put back: what a part is, and what stays in the file.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a test may panic"
)]

mod jsonc;

use confq_core::{File, PartFormat, Path, Plan, PutBack, PutBackOptions, Result, SplitBy, SplitOptions, parse_named};
use jsonc::Value;

const SETTINGS: &str = r#"// for everybody
{
  // the target
  "compilerOptions": {
    "target": "es5", // old browsers
    /* Modules,
       and what they need */
    "module": {
      "kind": "commonjs", /* or esnext */

      "lib": ["dom", /* two */ "es6"]
    },
    "strict": true
    // "noEmit": true
  },
  "include": ["src/**/*"], // all
}
"#;

fn options<'o>(at: Option<&'o Path>, pattern: Option<&'o str>) -> SplitOptions<'o> {
    SplitOptions {
        format: PartFormat::Json,
        at,
        name_pattern: pattern,
        ..SplitOptions::default()
    }
}

fn path(typed: &str) -> Option<Path> {
    (!typed.is_empty()).then(|| typed.parse().unwrap())
}

fn split(name: &str, text: &str, at: &str) -> Result<Plan> {
    parse_named(name, text)
        .valid()?
        .plan_split(&options(path(at).as_ref(), None))
}

fn files(plan: &Plan) -> Vec<File> {
    let file = |file: &confq_core::PlannedFile| File::yaml(&file.name, &file.part.text);
    plan.files().iter().map(file).collect()
}

fn put_back(name: &str, text: &str, at: &str, files: &[File], deletes_missing: bool) -> Result<PutBack> {
    let at = path(at);
    let options = PutBackOptions {
        split: options(at.as_ref(), None),
        deletes_missing,
        folders: &[],
    };
    parse_named(name, text).valid()?.put_back(files, &options)
}

/// Changes one part, checks that a second run has nothing to do, and returns the text.
fn with_part(text: &str, at: &str, part: &str, content: &str) -> String {
    let mut parts = files(&split("x.jsonc", text, at).unwrap());
    match parts.iter_mut().find(|file| file.name == part) {
        Some(file) => file.text = content.into(),
        None => parts.push(File::yaml(part, content)),
    }
    let back = put_back("x.jsonc", text, at, &parts, false).unwrap_or_else(|problem| panic!("{problem}\n{text}"));
    let after = back.changed.text;
    let again = put_back("x.jsonc", &after, at, &parts, false).unwrap();
    assert_eq!(again.changed.text, after, "the second run");
    assert!(again.parts.is_empty(), "{:?} in\n{after}", again.parts);
    after
}

fn without_part(text: &str, at: &str, part: &str) -> String {
    let mut parts = files(&split("x.jsonc", text, at).unwrap());
    parts.retain(|file| file.name != part);
    assert!(put_back("x.jsonc", text, at, &parts, false).is_err());
    let back = put_back("x.jsonc", text, at, &parts, true).unwrap_or_else(|problem| panic!("{problem}\n{text}"));
    back.changed.text
}

#[test]
fn a_part_has_the_value_and_the_comments_of_its_entry() {
    for (text, at, expected) in [
        (
            SETTINGS,
            "",
            vec![
                (
                    "compilerOptions.json",
                    "// the target\n{\n  \"target\": \"es5\", // old browsers\n  /* Modules,\n     and what they need */\n  \
                     \"module\": {\n    \"kind\": \"commonjs\", /* or esnext */\n\n    \"lib\": [\"dom\", /* two */ \"es6\"]\n  \
                     },\n  \"strict\": true\n  // \"noEmit\": true\n}\n",
                ),
                ("include.json", "[\"src/**/*\"] // all\n"),
            ],
        ),
        (
            SETTINGS,
            "compilerOptions",
            vec![
                ("target.json", "\"es5\" // old browsers\n"),
                (
                    "module.json",
                    "/* Modules,\n   and what they need */\n{\n  \"kind\": \"commonjs\", /* or esnext */\n\n  \
                     \"lib\": [\"dom\", /* two */ \"es6\"]\n}\n",
                ),
                ("strict.json", "true\n// \"noEmit\": true\n"),
            ],
        ),
        (
            "[1, /* two */ 2, {\"a\": /* in */ 3} /* on */]",
            "",
            vec![
                ("item-1.json", "1\n"),
                ("item-2.json", "/* two */\n2\n"),
                ("item-3.json", "{\"a\": /* in */ 3} /* on */\n"),
            ],
        ),
        // as in YAML, a comment directly below belongs to the entry if an empty line follows
        (
            "{\n\t\"a\": [\n\t\t1\n\t],\n\t// below a\n\n\t// head\n\n\t// above b\n\t\"b\": /* why */ 1\n}\n",
            "",
            vec![
                ("a.json", "[\n\t1\n]\n// below a\n"),
                ("b.json", "// head\n\n// above b\n/* why */\n1\n"),
            ],
        ),
        // the line with the comma is not empty
        (
            "{\n  \"a\": 1\n  ,\n  // below a\n\n  \"b\": 2\n}\n",
            "",
            vec![("a.json", "1\n// below a\n"), ("b.json", "2\n")],
        ),
        (
            "{\r  /* on\r     a */\r  \"a\": 1\r}\r",
            "",
            vec![("a.json", "/* on\r   a */\r1\r")],
        ),
        (
            "\u{feff}{\r\n    \"a\": {\r\n      \"b\": 1 // x\r\n    }\r\n}",
            "",
            vec![("a.json", "{\r\n  \"b\": 1 // x\r\n}\r\n")],
        ),
    ] {
        let plan = split("x.jsonc", text, at).unwrap();
        let found: Vec<_> = plan
            .files()
            .iter()
            .map(|file| (file.name.as_str(), file.part.text.as_str()))
            .collect();
        assert_eq!(found, expected, "{text}");
        let back = put_back("x.jsonc", text, at, &files(&plan), false).unwrap();
        assert_eq!((back.changed.text.as_str(), back.parts.len()), (text, 0));
    }
}

#[test]
fn keys_become_names() {
    let names = |text: &str, at: &str| -> Vec<String> {
        let plan = split("x.json", text, at).unwrap();
        plan.files().iter().map(|file| file.name.clone()).collect()
    };
    assert_eq!(
        names(
            r#"{"a": 1, "b.json": 2, "c.jsonc": 3, "a/b": 4, "./d": 5, "e.yml": 6, "__RAW": 7, "f": {"__RAW": 8}}"#,
            ""
        ),
        [
            "a.json",
            "b.json",
            "c.jsonc",
            "a/b.json",
            "d.json",
            "e.yml.json",
            "__RAW.json",
            "f.json"
        ]
    );
    assert_eq!(
        names(
            r#"{"paths": {"/": 1, "/pets": 2, "/pets/{id}": 3, "/pets/": 4}}"#,
            "paths"
        ),
        ["index.json", "pets.json", "pets/{id}.json", "pets/index.json"]
    );
    let list = r#"{"items": [{"apiVersion": "v1", "kind": "Pod", "metadata": {"name": "web"}}, 5]}"#;
    assert_eq!(names(list, "items"), ["pod-web.json", "item-2.json"]);
    let tree = parse_named("x.json", list);
    let plan = |pattern| tree.plan_split(&options(path("items").as_ref(), Some(pattern)));
    assert_eq!(plan("{index}.json").unwrap().files()[1].name, "2.json");
    let problem = plan("{index}.yml").unwrap_err();
    assert!(problem.message.contains("has no ending such as .json"), "{problem}");
}

#[test]
fn what_has_no_place_is_named() {
    for (name, text, expected, hint) in [
        (
            "x.json",
            "{\"\": 1}",
            "the key \"\" gives no usable file name",
            "'{index}.json'",
        ),
        (
            "x.json",
            "{\"a/\": 1}",
            "the key \"a/\" gives no usable file name",
            "'{index}.json'",
        ),
        (
            "x.json",
            "{\".\": 1}",
            "the key \".\" gives no usable file name",
            "'{index}.json'",
        ),
        (
            "x.json",
            "{\"../a\": 1}",
            "leads out of the target folder",
            "'{index}.json'",
        ),
        (
            "x.json",
            "{\"a\\nb\": 1}",
            "contains a control character",
            "'{index}.json'",
        ),
        ("x.json", "{\"a\": 1, \"A\": 2}", "give the same file", "'{index}.json'"),
        (
            "x.json",
            "{\"a\": 1, \"a.json\": 2}",
            "give the same file",
            "'{index}.json'",
        ),
        ("x.yml", "{\"a\": 1}", "was not read as JSON", ""),
        ("x.json", "a: 1\n", "was not read as JSON", ""),
        ("x.json", "{}", "", ""),
    ] {
        let found = split(name, text, "");
        if expected.is_empty() {
            assert!(found.unwrap().files().is_empty());
            continue;
        }
        let problem = found.unwrap_err();
        assert!(problem.message.contains(expected), "{text}: {problem}");
        assert!(problem.hint.contains(hint), "{text}: {}", problem.hint);
    }
    let by_document = SplitOptions {
        by: SplitBy::Document,
        ..options(None, None)
    };
    let problem = parse_named("x.json", "{\"a\": 1}").plan_split(&by_document);
    assert!(problem.unwrap_err().message.contains("only one document"));
    let plan = split("x.jsonc", SETTINGS, "").unwrap();
    let notes: Vec<_> = plan.notes().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        ["line 1, column 1: no part has the comment \"// for everybody\", because it is outside of the brackets"]
    );
    let plan = split("x.jsonc", "// password: hunter2\n{\"a\": 1}", "").unwrap();
    let note = plan.notes().next().unwrap().message.clone();
    assert!(note.contains("the comment \"// password: ...\","), "{note}");
    assert_eq!(
        split("x.jsonc", SETTINGS, "compilerOptions").unwrap().notes().count(),
        0
    );
}

#[test]
fn a_changed_part_changes_only_its_place() {
    let three = "{\n  // on a\n  \"a\": 1, // at a\n\n  \"b\": {\n    \"x\": 1,\n\n    \"y\": 2\n  },\n  \"c\": 3\n}\n";
    for (text, part, content, old, new) in [
        (three, "a.json", "// on a\n5 // at a\n", "1, // at a", "5, // at a"),
        // only the comments
        (
            three,
            "a.json",
            "// ON a\n1 // AT a\n",
            "// on a\n  \"a\": 1, // at a",
            "// ON a\n  \"a\": 1, // AT a",
        ),
        (
            three,
            "a.json",
            "// on a\n// and more\n1 // at a\n",
            "// on a\n",
            "// on a\n  // and more\n",
        ),
        (
            three,
            "a.json",
            "1\n",
            "  // on a\n  \"a\": 1, // at a\n",
            "  \"a\": 1,\n",
        ),
        (
            three,
            "a.json",
            "// on a\n1 // at a\n// below\n",
            "// at a\n",
            "// at a\n  // below\n",
        ),
        (
            three,
            "c.json",
            "/* on\n   c */\n3\n",
            "  \"c\"",
            "  /* on\n     c */\n  \"c\"",
        ),
        (
            three,
            "c.json",
            "3 // at c\n// below\n",
            "3\n",
            "3 // at c\n  // below\n",
        ),
        (
            three,
            "b.json",
            "// b\n{\n  \"x\": 1,\n\n  \"y\": [\n    2\n  ]\n} // b\n",
            "  \"b\": {\n    \"x\": 1,\n\n    \"y\": 2\n  },",
            "  // b\n  \"b\": {\n    \"x\": 1,\n\n    \"y\": [\n      2\n    ]\n  }, // b",
        ),
        // the indentation of the whole part does not matter
        (
            three,
            "c.json",
            "    {\n      \"z\": 1\n    }\n",
            "3\n",
            "{\n    \"z\": 1\n  }\n",
        ),
        ("{\"a\": 1, \"b\": 2}", "a.json", "// c\n1", "{", "{\n  // c\n  "),
        ("{\"a\": 1, \"b\": 2}", "a.json", "1 // c", "1, ", "1, // c\n  "),
        ("{\"a\": 1, \"b\": 2}", "a.json", "1 /* c */", "1", "1 /* c */"),
        ("{\"a\": 1, \"b\": 2}", "b.json", "2 // c", "2", "2 // c\n"),
        ("{\"a\": 1, \"b\": 2}", "b.json", "// c\n2", ", ", ",\n  // c\n  "),
        ("[1, /* x */ 2]", "item-2.json", "/* y */ 2", "x", "y"),
        ("[1, /* x */ 2]", "item-2.json", "// y\n2", " /* x */ ", "\n  // y\n  "),
        ("[1, /* x */ 2]", "item-2.json", "2", "/* x */ ", ""),
        (
            "{\"a\": /* x */ 1}",
            "a.json",
            "/* x */\n// y\n1",
            "\"a\": /* x */ ",
            "\n  /* x */\n  // y\n  \"a\": ",
        ),
        // lines with spaces and an odd indentation stay
        (
            "{\n  \"a\": [\n   1,\n \n     2 ]\n}",
            "a.json",
            "[\n 1,\n\n   3 ]",
            "2",
            "3",
        ),
    ] {
        assert_eq!(
            with_part(text, "", part, content),
            text.replacen(old, new, 1),
            "{content}"
        );
    }
    let windows = three.replace('\n', "\r\n");
    let found = with_part(&windows, "", "c.json", "// c\n[\n  3\n]\n");
    assert_eq!(
        found,
        windows.replace("  \"c\": 3", "  // c\r\n  \"c\": [\r\n    3\r\n  ]")
    );
}

#[test]
fn new_parts_go_to_the_end() {
    for (text, content, expected) in [
        (
            "{\n  \"a\": 1\n}\n",
            "{\n  \"x\": 1\n}\n",
            "{\n  \"a\": 1,\n  \"n\": {\n    \"x\": 1\n  }\n}\n",
        ),
        (
            "{\n\t\"a\": 1, // a\n}\n",
            "// n\n2 // too\n",
            "{\n\t\"a\": 1, // a\n\t// n\n\t\"n\": 2, // too\n}\n",
        ),
        ("{\"a\": 1}", "2\n", "{\"a\": 1, \"n\": 2}"),
        ("{\"a\": 1,}", "2 // n\n", "{\"a\": 1,\n  \"n\": 2, // n\n}"),
        ("{\"a\": 1 /* a */}", "2", "{\"a\": 1, /* a */\n  \"n\": 2\n}"),
        // the comment below stays with the entry above
        (
            "{\n  \"a\": 1\n  // in\n} // end\n",
            "2",
            "{\n  \"a\": 1,\n  // in\n\n  \"n\": 2\n} // end\n",
        ),
        (
            "{\n  \"a\": 1\n\n  // in\n}\n",
            "2",
            "{\n  \"a\": 1,\n  // in\n\n  \"n\": 2\n}\n",
        ),
    ] {
        assert_eq!(with_part(text, "", "n.json", content), expected, "{text}");
    }
    // the comment in front of the comma is about the next entry
    let first = "{\n  \"a\": 1 // one\n  // about b\n  , \"b\": 2\n}\n";
    assert_eq!(with_part(first, "", "a.json", "3"), first.replace("1 // one", "3"));
    assert_eq!(
        with_part(&first.replace(" // one", ""), "", "a.json", "3 // new"),
        first.replace("1 // one", "3 // new")
    );
    let nested = "{\n  \"a\": {},\n  \"b\": [\n    1\n  ]\n}\n";
    assert_eq!(
        with_part(nested, "a", "n.json", "[\n  1\n]"),
        nested.replace("{}", "{\n    \"n\": [\n      1\n    ]\n  }")
    );
    assert_eq!(
        with_part(nested, "b", "item-2.json", "2"),
        nested.replace("1\n", "1,\n    2\n")
    );
    let add = |text: &str, new: &[(&str, &str)]| {
        let mut parts = files(&split("x.json", text, "").unwrap());
        parts.extend(new.iter().map(|(name, text)| File::yaml(*name, *text)));
        put_back("x.json", text, "", &parts, false)
    };
    let found = add(
        "{\"a.b\": 1}",
        &[
            ("p10.json", "10"),
            ("p9.json", "9"),
            ("q/r.json", "0"),
            ("x.yml", "1"),
            ("k\"", "1"),
        ],
    );
    assert_eq!(
        found.unwrap().changed.text,
        "{\"a.b\": 1, \"p9\": 9, \"p10\": 10, \"q/r\": 0}"
    );
    let found = add("{\"a.json\": 1}", &[("b.json", "2")]);
    assert_eq!(found.unwrap().changed.text, "{\"a.json\": 1, \"b.json\": 2}");
    let found = add("{\"/a\": 1}", &[("b/{c}.json", "2")]);
    assert_eq!(found.unwrap().changed.text, "{\"/a\": 1, \"/b/{c}\": 2}");
    for (text, name, content, expected) in [
        ("{ // c\n}", "n.json", "1", "empty except for a comment"),
        ("[1]", "zwei.json", "2", "would get the name item-2.json"),
        ("{\"a\": 1}", "n.json", "", "there is no value in the file"),
        ("{\"a\": 1}", "n.json", "// c", "there is no value in the file"),
        ("{\"a\": 1}", "n.json", "{b: 1}", "only JSON5 allows"),
        ("{\"a\": 1}", "n.json", "b: 1", "a map needs braces in JSON"),
        (
            "{\"a\": 1}",
            "a.json",
            "\"secret",
            "this quote is not closed on its line",
        ),
    ] {
        let mut parts = files(&split("x.json", text, "").unwrap());
        parts.retain(|file| file.name != name);
        parts.push(File::yaml(name, content));
        let problem = put_back("x.json", text, "", &parts, false).unwrap_err();
        assert!(problem.message.contains(expected), "{content}: {problem}");
        assert!(
            problem.message.contains(name) && !problem.message.contains("secret"),
            "{problem}"
        );
    }
}

#[test]
fn a_part_that_is_gone_takes_its_comments_along() {
    for (part, at, old, new) in [
        (
            "target.json",
            "compilerOptions",
            "    \"target\": \"es5\", // old browsers\n",
            "",
        ),
        (
            "strict.json",
            "compilerOptions",
            "    },\n    \"strict\": true\n    // \"noEmit\": true\n",
            "    }\n",
        ),
        ("include.json", "", "  \"include\": [\"src/**/*\"], // all\n", ""),
    ] {
        assert_eq!(without_part(SETTINGS, at, part), SETTINGS.replace(old, new), "{part}");
    }
    let text = "{\n  \"a\": 1,\n\n  /* old\n     words */\n  // more\n\n  \"b\": 2\n}\n";
    let back = put_back("x.jsonc", text, "", &[File::yaml("a.json", "1")], true).unwrap();
    let notes: Vec<_> = back.changed.notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        ["line 4, column 3: this comment goes too, because it was in b.json: /* old and 2 more lines"]
    );
    let found = without_part(SETTINGS, "compilerOptions", "module.json");
    assert!(
        !found.contains("Modules") && found.contains("es5\", // old browsers\n    \"strict\""),
        "{found}"
    );
}

#[test]
fn json5_and_single_words_are_parts_too() {
    let text = "{ // c\n  name: 'x', // n\n  $b: [0xFF, .5,],\n}";
    let plan = split("x.json5", text, "").unwrap();
    assert_eq!(
        files(&plan).iter().map(|file| file.text.as_str()).collect::<Vec<_>>(),
        ["// c\n'x' // n\n", "[0xFF, .5,]\n"]
    );
    let mut parts = files(&plan);
    parts[1].text = "['y']\n".into();
    let back = put_back("x.json5", text, "", &parts, false).unwrap();
    assert_eq!(back.changed.text, text.replace("[0xFF, .5,]", "['y']"));
    // the name says JSON5, also if nothing in the file needs it
    let back = put_back("x.json5", "{\"a\": 1}", "", &[File::yaml("a.json", "'y'")], false).unwrap();
    assert_eq!(back.changed.text, "{\"a\": 'y'}");
}

#[test]
fn a_comment_behind_an_indented_bracket_keeps_its_blanks() {
    for text in [
        "{\n  \"a\": [\n  1,\n    2] /* one\n      two */,\n  \"b\": 2\n}\n",
        "{\n  \"a\": [\n  1,\n    2] /* one\n two\n        three */\n}\n",
        "{\n  \"a\": 1 /* one\n      two */ /* three\n        four */\n}\n",
    ] {
        let mut parts = files(&split("x.json", text, "").unwrap());
        let back = put_back("x.json", text, "", &parts, false).unwrap();
        assert_eq!(back.changed.text, text);
        parts[0].text = parts[0].text.replace('1', "3");
        let back = put_back("x.json", text, "", &parts, false).unwrap();
        assert_eq!(back.changed.text, text.replace('1', "3"));
    }
}

/// Every part looked at the rest of its line, which is the whole file here.
#[test]
fn many_parts_on_one_line_are_fast() {
    let entry = |number: usize| format!("\"k{number}\": {{\"a\": {number}, \"b\": [1, 2, 3, 4, 5, 6, 7, 8, 9]}}");
    let text = format!("{{{}}}", (0..2000).map(entry).collect::<Vec<_>>().join(", "));
    let start = std::time::Instant::now();
    let mut parts = files(&split("x.json", &text, "").unwrap());
    for part in &mut parts {
        part.text = part.text.replace("\"a\"", "\"z\"");
    }
    let back = put_back("x.json", &text, "", &parts, false).unwrap();
    assert_eq!(back.changed.text, text.replace("\"a\"", "\"z\""));
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    fn is_one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn pick(&mut self, parts: &[&'static str]) -> &'static str {
        parts[self.below(parts.len())]
    }
}

/// Writes texts with comments in every place where one can stand.
struct Maker {
    numbers: Numbers,
    newline: &'static str,
    step: &'static str,
    has_comments: bool,
    /// Each comment has its own number.
    count: usize,
}

impl Maker {
    fn comment(&mut self, chance: usize, ends_line: bool, margin: &str) -> String {
        if !self.has_comments || !self.numbers.is_one_in(chance) {
            return String::new();
        }
        self.count += 1;
        let words = self.numbers.pick(&["ä", "\"q\": {", "a, b: [", "# x", "// y"]);
        let number = self.count;
        match self.numbers.below(5) {
            0 | 1 if ends_line => format!("// {words} {number}"),
            2 => format!("/* {words}{}{margin}   more {number} */", self.newline),
            _ => format!("/* {words} {number} */"),
        }
    }

    fn lines(&mut self, chance: usize, margin: &str) -> String {
        let mut text = String::new();
        while self.numbers.is_one_in(chance) {
            let comment = self.comment(1, true, margin);
            if !comment.is_empty() {
                text += &format!("{margin}{comment}{}", self.newline);
            }
            if self.numbers.is_one_in(4) {
                text += self.numbers.pick(&["", "", " "]);
                text += self.newline;
            }
        }
        text
    }

    fn value(&mut self, depth: usize, margin: &str) -> String {
        if depth == 0 || self.numbers.is_one_in(3) {
            let words = [
                "1",
                "-0.5",
                "true",
                "null",
                "\"x\"",
                "\"a // b\"",
                "\"/*c*/\"",
                "\"\\\"q\\\\\"",
                "{}",
                "[]",
            ];
            return self.numbers.pick(&words).into();
        }
        let is_map = self.numbers.below(3) > 0;
        let is_long = self.numbers.below(4) > 0;
        let (open, close) = if is_map { ('{', '}') } else { ('[', ']') };
        let inner = if is_long {
            format!("{margin}{}", self.step)
        } else {
            margin.to_string()
        };
        let mut text = String::from(open);
        let count = 1 + self.numbers.below(4);
        // the next entry is on the same line
        let mut is_beside = false;
        for number in 0..count {
            if is_long && !is_beside {
                text += self.newline;
                text += &self.lines(4, &inner);
                text += &inner;
            }
            text += &self.comment(9, false, &inner);
            if is_map {
                let key = self.numbers.pick(&["k", "a b", "x.y", "ü"]);
                let (before, behind) = (self.comment(20, false, &inner), self.comment(20, false, &inner));
                text += &format!("\"{key}{number}\"{before}:{behind} ");
            }
            text += &self.value(depth - 1, &inner);
            text += &self.comment(9, false, &inner);
            if number + 1 < count || self.has_comments && self.numbers.is_one_in(3) {
                if is_long && self.numbers.is_one_in(10) {
                    text += &format!(" {}{}{inner}", self.comment(2, true, &inner), self.newline);
                }
                text += ",";
            }
            if is_long {
                text += " ";
                is_beside = number + 1 < count && self.numbers.is_one_in(8);
                text += &self.comment(4, !is_beside, &inner);
                if number + 1 == count && self.numbers.is_one_in(3) {
                    text += self.newline;
                    text += &self.lines(2, &inner);
                    text = text.trim_end().into();
                }
            }
        }
        if is_long {
            text += self.newline;
            text += margin;
        }
        text.push(close);
        text
    }

    /// A new text for a part, sometimes with another indentation.
    fn part(&mut self) -> String {
        let margin = self.numbers.pick(&["", "", "    "]);
        let mut text = self.lines(3, margin) + margin;
        text += &self.value(2, margin);
        text += " ";
        text += &self.comment(3, true, margin);
        text += self.newline;
        text + &self.lines(3, margin)
    }
}

fn entries(value: &Value) -> usize {
    match value {
        Value::List(items) => items.len(),
        Value::Map(entries) => entries.len(),
        _ => 0,
    }
}

fn sorted(mut comments: Vec<String>) -> Vec<String> {
    comments.sort();
    comments
}

fn comments_of<'f>(parts: impl IntoIterator<Item = &'f File>) -> Vec<String> {
    let read =
        |file: &File| jsonc::read(&file.text).unwrap_or_else(|| panic!("{} is no JSON\n{}", file.name, file.text));
    sorted(parts.into_iter().flat_map(|file| read(file).comments).collect())
}

/// The parts are from the value of this key, or from the whole text.
fn around(at: &str, value: &Value) -> Value {
    if at.is_empty() {
        return value.clone();
    }
    let other = Value::Word("1".into());
    Value::Map(vec![(at.into(), value.clone()), ("other".into(), other)])
}

/// Puts the parts back and lets the other reader judge the result.
fn judged(
    (text, at): (&str, &str),
    parts: &[File],
    unchanged: &[File],
    outside: &[String],
    expected: &Value,
    what: &str,
) -> String {
    let what = format!("{what} in\n{text}");
    let back = put_back("x.json", text, at, parts, true).unwrap_or_else(|problem| panic!("{problem}: {what}"));
    let after = back.changed.text;
    let what = format!("{what}\nbecame\n{after}");
    let found = jsonc::read(&after).unwrap_or_else(|| panic!("this is no JSON any more: {what}"));
    assert_eq!(found.value, around(at, expected), "{what}");
    let wanted = [comments_of(parts), outside.to_vec()].concat();
    assert_eq!(sorted(found.comments), sorted(wanted), "{what}");
    let is_list = matches!(expected, Value::List(_));
    let plan = split("x.json", &after, at).unwrap();
    for file in unchanged {
        let again = plan.files().iter().find(|again| is_list || again.name == file.name);
        assert!(
            is_list || again.unwrap().part.text == file.text,
            "{} changed: {what}",
            file.name
        );
    }
    if plan.files().len() == parts.len() && plan.files().iter().zip(parts).all(|(one, two)| one.name == two.name) {
        let again = put_back("x.json", &after, at, parts, false).unwrap();
        assert_eq!(again.changed.text, after, "the second run: {what}");
        assert!(again.parts.is_empty(), "{:?} in the second run: {what}", again.parts);
    }
    after
}

#[test]
fn another_reader_agrees_on_random_parts() {
    let mut tried = 0;
    for seed in 0..1500 {
        let mut maker = Maker {
            numbers: Numbers(seed * 7919),
            newline: if seed % 5 == 0 { "\r\n" } else { "\n" },
            step: if seed % 7 == 0 { "\t" } else { "  " },
            has_comments: seed % 4 > 0,
            count: 0,
        };
        let at = maker.numbers.pick(&["", "", "in"]);
        let newline = maker.newline;
        let (start, margin) = if at.is_empty() {
            (maker.lines(5, ""), "")
        } else {
            (format!("{{ {}\"in\": ", maker.comment(3, false, "")), maker.step)
        };
        let value = maker.value(3, margin);
        if !value.starts_with(['{', '[']) || value.len() == 2 {
            continue;
        }
        let end = if at.is_empty() {
            format!(" {}{newline}", maker.comment(5, true, ""))
        } else {
            format!(", {}{newline}\"other\": 1}}", maker.comment(3, true, ""))
        };
        let text = format!("{start}{value}{end}");
        let outside = jsonc::read(&format!("{start}1{end}")).unwrap().comments;
        let whole = jsonc::read(&text).unwrap();
        assert_eq!(whole.comments.len(), maker.count, "{text}");
        let before = jsonc::read(&value).unwrap();
        let plan = split("x.json", &text, at).unwrap_or_else(|problem| panic!("{problem}: {text}"));
        let parts = files(&plan);
        assert_eq!(parts.len(), entries(&before.value), "{text}");
        for (number, part) in parts.iter().enumerate() {
            let own = match &before.value {
                Value::List(items) => &items[number],
                Value::Map(entries) => &entries[number].1,
                _ => panic!("there are no entries"),
            };
            let found = jsonc::read(&part.text).unwrap_or_else(|| panic!("{}: {}\n{text}", part.name, part.text));
            assert_eq!(found.value, *own, "{}: {}\n{text}", part.name, part.text);
            assert!(found.is_plain || !before.is_plain, "{text}");
        }
        assert_eq!(comments_of(&parts), sorted(before.comments), "{text}");
        let place = (text.as_str(), at);
        assert_eq!(judged(place, &parts, &parts, &outside, &before.value, "nothing"), text);

        let is_list = matches!(before.value, Value::List(_));
        let mut changed = parts.clone();
        let mut same = Vec::new();
        let mut expected = before.value.clone();
        for (number, part) in changed.iter_mut().enumerate() {
            if maker.numbers.is_one_in(2) {
                same.push(part.clone());
                continue;
            }
            part.text = match maker.numbers.below(4) {
                0 => jsonc::read(&part.text)
                    .map(|_| part.text.replace("ä", "ö").replace("true", "false"))
                    .unwrap(),
                1 => format!("{}{}", maker.lines(2, ""), part.text),
                _ => maker.part(),
            };
            let new = jsonc::read(&part.text).unwrap_or_else(|| panic!("{}", part.text)).value;
            match &mut expected {
                Value::List(items) => items[number] = new,
                Value::Map(entries) => entries[number].1 = new,
                _ => panic!("there are no entries"),
            }
        }
        let shown = |parts: &[File]| -> String {
            parts
                .iter()
                .map(|file| format!("{}: {:?}\n", file.name, file.text))
                .collect()
        };
        judged(
            place,
            &changed,
            &same,
            &outside,
            &expected,
            &format!("change to\n{}", shown(&changed)),
        );

        let mut more = changed.clone();
        for number in 0..1 + maker.numbers.below(2) {
            let (name, content) = if is_list {
                (format!("item-{}.json", parts.len() + number + 1), maker.part())
            } else {
                (format!("new{number}.json"), maker.part())
            };
            let new = jsonc::read(&content).unwrap().value;
            match &mut expected {
                Value::List(items) => items.push(new),
                Value::Map(entries) => entries.push((format!("new{number}"), new)),
                _ => panic!("there are no entries"),
            }
            more.push(File::yaml(name, content));
        }
        // empty lines between the comments below the last entry cannot stay above a new one
        same.retain(|file| file.name != parts[parts.len() - 1].name);
        judged(
            place,
            &more,
            &same,
            &outside,
            &expected,
            &format!("change and add\n{}", shown(&more)),
        );

        if let Value::List(items) = &mut expected {
            // a new item cannot keep its number if an old one goes
            items.truncate(parts.len());
            more.truncate(parts.len());
        }
        let mut names = String::new();
        while entries(&expected) > 1 && (names.is_empty() || maker.numbers.is_one_in(2)) {
            let gone = maker.numbers.below(entries(&expected));
            match &mut expected {
                Value::List(items) => drop(items.remove(gone)),
                Value::Map(entries) => drop(entries.remove(gone)),
                _ => panic!("there are no entries"),
            }
            let name = more.remove(gone).name;
            same.retain(|file| file.name != name);
            names += &format!("{name} ");
        }
        // at least one of the old parts has to be there
        if parts.iter().any(|old| more.iter().any(|file| file.name == old.name)) {
            let what = format!("remove {names}, change and add\n{}", shown(&more));
            judged(place, &more, &same, &outside, &expected, &what);
        }
        tried += 1;
    }
    assert!(tried > 500, "{tried}");
}
