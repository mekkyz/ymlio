//! Runs <https://github.com/json-schema-org/JSON-Schema-Test-Suite> if `JSON_SCHEMA_TESTS` names its folder.
#![cfg(feature = "second-opinion")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

mod suite;

use confq_core::schema::{Draft, Schema};
use confq_core::{Kind, NodeId, Options, Templates, Tree, parse_with};
use std::collections::BTreeMap;

const DRAFTS: [(usize, Draft); 5] = [
    (4, Draft::Four),
    (6, Draft::Six),
    (7, Draft::Seven),
    (2019, Draft::Of2019),
    (2020, Draft::Of2020),
];

/// The start of `FILE: CASE` for everything that is left out on purpose.
const LEFT_OUT: [(&str, &str); 18] = [
    ("format-", "format is not checked"),
    ("content: ", "nobody has to look into an encoded text"),
    ("dynamicRef: ", DYNAMIC),
    ("recursiveRef: ", DYNAMIC),
    ("unevaluatedItems: unevaluatedItems with $dynamicRef", DYNAMIC),
    ("unevaluatedItems: unevaluatedItems with $recursiveRef", DYNAMIC),
    ("unevaluatedProperties: unevaluatedProperties with $dynamicRef", DYNAMIC),
    (
        "unevaluatedProperties: unevaluatedProperties with $recursiveRef",
        DYNAMIC,
    ),
    ("vocabulary: ", "every schema has all keywords of its draft"),
    ("ecmascript-regex: ECMA 262 \\S", "it fits rare blanks such as U+00A0"),
    (
        "ecmascript-regex: ECMA 262 \\s",
        "it does not fit rare blanks such as U+00A0",
    ),
    (
        "ecmascript-regex: ECMA 262 regex . does not",
        "it fits rare line breaks such as U+2028",
    ),
    ("ecmascript-regex: pattern with non-ASCII digits", UNREAD),
    ("ecmascript-regex: patternProperties with non-ASCII digits", UNREAD),
    ("ecmascript-regex: patterns always use unicode semantics", UNREAD),
    ("pattern: pattern with Unicode property escape", UNREAD),
    (
        "patternProperties: patternProperties with Unicode property escape",
        UNREAD,
    ),
    ("zero-terminated-floats: ", "1.0 is a whole number in all drafts"),
];

const UNREAD: &str = "\\p is not read";

const DYNAMIC: &str = "$dynamicRef and $recursiveRef are read like $ref";

fn read(text: &str) -> Tree<'_> {
    let options = Options {
        templates: Templates::Never,
        ..Options::default()
    };
    parse_with(text, options).valid().unwrap()
}

struct Case<'t> {
    tree: &'t Tree<'t>,
    node: NodeId,
}

impl<'t> Case<'t> {
    fn get(&self, key: &str) -> Option<NodeId> {
        self.tree
            .entries(self.node)
            .find(|(name, _)| self.tree.value(*name) == key)
            .map(|(_, value)| value)
    }

    fn text(&self, key: &str) -> Option<&'t str> {
        self.get(key).map(|value| self.tree.raw(self.tree.node(value).span))
    }

    fn word(&self, key: &str) -> String {
        self.get(key)
            .map(|value| self.tree.value(value).into_owned())
            .unwrap_or_default()
    }

    fn list(&self, key: &str) -> Vec<Case<'t>> {
        let list = self.get(key).unwrap();
        assert_eq!(self.tree.node(list).kind, Kind::List);
        self.tree.children(list).map(|node| Case { node, ..*self }).collect()
    }
}

/// Such as `6,<=2019`, see the page of the suite.
fn counts_for(compatibility: &str, draft: usize) -> bool {
    let mut counts = true;
    for part in compatibility.split(',').filter(|part| !part.is_empty()) {
        let number = part.trim_start_matches(['<', '=']).parse().unwrap();
        counts = match part.trim_end_matches(|sign: char| sign.is_ascii_digit()) {
            "<=" => draft <= number,
            "=" => draft == number,
            _ => draft >= number,
        };
        if draft <= number {
            break;
        }
    }
    counts
}

fn run(case: &Case, file: &str, draft: (usize, Draft), wrong: &mut Vec<String>) -> usize {
    let (number, draft) = draft;
    let schema = read(case.text("schema").unwrap());
    let others = case.get("externalSchemas").map(|node| Case { node, ..*case });
    let others: Vec<(String, Tree)> = others.map_or_else(Vec::new, |others| {
        let entries = others.tree.entries(others.node);
        let entry = |(key, value)| {
            let text = others.tree.raw(others.tree.node(value).span);
            (others.tree.value(key).into_owned(), read(text))
        };
        entries.map(entry).collect()
    });
    let mut files = vec![("", &schema)];
    files.extend(others.iter().map(|(address, tree)| (address.as_str(), tree)));
    let read_schema = Schema::new(&files, draft).unwrap();
    let mut right = 0;
    for test in case.list("tests") {
        let data = read(test.text("data").unwrap());
        let expected = test.word("valid") == "true";
        if read_schema.fits(&data, 0) == expected {
            right += 1;
        } else {
            let (case, test) = (case.word("description"), test.word("description"));
            let schema = schema.text().split_whitespace().collect::<Vec<_>>().join(" ");
            wrong.push(format!(
                "{number} {file}: {case}: {test}: {expected}\n    {schema}\n    {}",
                data.text()
            ));
        }
    }
    right
}

#[test]
fn every_case_gives_its_answer() {
    let Some(folder) = suite::folder("JSON_SCHEMA_TESTS") else {
        return;
    };
    let folder = folder.join("validation/tests");
    let (mut right, mut left_out, mut wrong) = (BTreeMap::new(), BTreeMap::new(), Vec::new());
    for folder in [folder.clone(), folder.join("optional")] {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        files.retain(|file| file.extension().is_some_and(|end| end == "json"));
        files.sort();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let tree = read(&text);
            let node = tree.documents()[0].root.unwrap();
            let name = file.file_stem().unwrap().to_str().unwrap();
            for case in (Case { tree: &tree, node }).list("tests") {
                let full = format!("{name}: {}", case.word("description"));
                let is_left_out = LEFT_OUT.iter().any(|(start, _)| full.starts_with(start));
                for draft in DRAFTS {
                    if !counts_for(&case.word("compatibility"), draft.0) {
                        continue;
                    }
                    if is_left_out {
                        *left_out.entry(draft.0).or_insert(0) += case.list("tests").len();
                    } else {
                        *right.entry(draft.0).or_insert(0) += run(&case, name, draft, &mut wrong);
                    }
                }
            }
        }
    }
    println!("right {right:?}, left out {left_out:?}, wrong {}", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        right.len() == DRAFTS.len() && right.values().all(|count| *count > 700),
        "{right:?}"
    );
}
