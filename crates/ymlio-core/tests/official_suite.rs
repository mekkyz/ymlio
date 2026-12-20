//! The official YAML test suite, <https://github.com/yaml/yaml-test-suite>. It is not a part of this repository:
//! `YAML_TEST_SUITE` names its folder `src`, and without it this test is left out.
#![allow(
    clippy::unwrap_used,
    clippy::string_slice,
    clippy::indexing_slicing,
    reason = "a test may panic"
)]

#[path = "../examples/locate/events.rs"]
mod events;

use std::collections::HashMap;
use std::path::PathBuf;
use ymlio_core::{Options, parse, parse_with, second_opinion};

/// These texts are wrong, but common programs read them, so they are only refused in strict mode.
const ONLY_STRICT: [&str; 8] = [
    "9C9N/0", "9JBA/0", "CVW2/0", "DK95/1", "QB6E/0", "SU5Z/0", "VJP3/0", "Y79Y/3",
];

struct Case {
    name: String,
    text: String,
    events: String,
    is_wrong: bool,
}

/// The suite writes characters that nobody can see with signs.
fn text_of(written: &str) -> String {
    let mut text = written.replace('␣', " ");
    while let Some(end) = text.find('»') {
        let start = text[..end].trim_end_matches('—').len();
        text.replace_range(start..end + '»'.len_utf8(), "\t");
    }
    let text = text.replace('⇔', "\u{FEFF}").replace('↵', "").replace('←', "\r");
    text.strip_suffix("∎\n").map_or(text.clone(), String::from)
}

fn events_of(written: &str) -> String {
    let line = |line: &str| {
        line.trim_start()
            .replace("<SPC>", " ")
            .replace("<TAB>", "\\t")
            .replace('␣', " ")
    };
    written.lines().map(|event| line(event) + "\n").collect()
}

fn cases(folder: PathBuf) -> Vec<Case> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.retain(|file| file.extension().is_some_and(|extension| extension == "yaml"));
    files.sort();
    let mut cases = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let tree = parse(&text).valid().unwrap();
        // a field that is not there is the one of the test before
        let mut fields = HashMap::new();
        for (number, test) in tree.children(tree.documents()[0].root.unwrap()).enumerate() {
            for field in ["fail", "skip"] {
                fields.remove(field);
            }
            for (key, value) in tree.entries(test) {
                fields.insert(tree.value(key).into_owned(), tree.value(value).into_owned());
            }
            if fields.contains_key("skip") {
                break;
            }
            cases.push(Case {
                name: format!("{}/{number}", file.file_stem().unwrap().display()),
                text: text_of(&fields["yaml"]),
                events: fields.get("tree").map(|tree| events_of(tree)).unwrap_or_default(),
                is_wrong: fields.contains_key("fail"),
            });
        }
    }
    cases
}

#[test]
fn the_official_test_suite() {
    let Some(folder) = std::env::var_os("YAML_TEST_SUITE") else {
        eprintln!("left out, because YAML_TEST_SUITE names no folder");
        return;
    };
    let strict = Options {
        is_strict: true,
        ..Options::default()
    };
    let cases = cases(folder.into());
    assert!(cases.len() >= 402, "only {} tests were found", cases.len());
    let (mut failed, mut only_strict) = (Vec::new(), Vec::new());
    for case in &cases {
        let trees = [parse_with(&case.text, strict), parse(&case.text)];
        assert!(trees.iter().all(ymlio_core::Tree::is_covered), "{}", case.name);
        let [is_refused, is_refused_by_default] = [0, 1].map(|mode| !trees[mode].problems().is_empty());
        if case.is_wrong {
            if !is_refused {
                failed.push(format!("{} is read although it is wrong", case.name));
            } else if !is_refused_by_default {
                only_strict.push(case.name.as_str());
            }
            continue;
        }
        for tree in &trees {
            let found = events::events(tree);
            if found != case.events {
                failed.push(format!("{}\n{}\nshould be\n{}", case.name, found, case.events));
            }
            if let Err(problem) = second_opinion::ask(tree) {
                failed.push(format!("{}: {problem}", case.name));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {}:\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
    assert_eq!(only_strict, ONLY_STRICT);
}
