//! Runs <https://github.com/toml-lang/toml-test> if `TOML_TESTS` names its folder.
#![cfg(feature = "second-opinion")]
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "a test may panic"
)]

mod suite;

use confq_core::reader::Meaning;
use confq_core::{Kind, NodeId, Tree, parse_named, parse_only_json, second_opinion};
use std::collections::BTreeMap;

/// No TOML, but lists in YAML, and such a file is read as YAML as in version 1.0.
const YAML: [&str; 7] = [
    "invalid/table/empty-implicit-table.toml",
    "invalid/table/empty.toml",
    "invalid/table/equals-sign.toml",
    "invalid/table/llbrace.toml",
    "invalid/table/rrbrace.toml",
    "invalid/table/trailing-dot.toml",
    "invalid/table/whitespace.toml",
];

/// A value of the suite is `{"type": "integer", "value": "1"}`.
fn differences(toml: (&Tree, NodeId), json: (&Tree, NodeId), path: &str, wrong: &mut Vec<String>) {
    let (tree, node) = toml;
    let entries: BTreeMap<_, _> = json
        .0
        .entries(json.1)
        .map(|(key, value)| (json.0.value(key), value))
        .collect();
    match (tree.node(node).kind, json.0.node(json.1).kind) {
        (Kind::Map, Kind::Map) => {
            let found: BTreeMap<_, _> = tree
                .entries(node)
                .map(|(key, value)| (tree.value(key), value))
                .collect();
            if !found.keys().eq(entries.keys()) {
                wrong.push(format!("{path}: {:?} should be {:?}", found.keys(), entries.keys()));
                return;
            }
            for (key, value) in found {
                differences((tree, value), (json.0, entries[&key]), &format!("{path}.{key}"), wrong);
            }
        }
        (Kind::List, Kind::List) => {
            let (found, expected): (Vec<_>, Vec<_>) =
                (tree.children(node).collect(), json.0.children(json.1).collect());
            if found.len() != expected.len() {
                wrong.push(format!("{path}: {} items should be {}", found.len(), expected.len()));
            }
            for (number, (one, two)) in found.into_iter().zip(expected).enumerate() {
                differences((tree, one), (json.0, two), &format!("{path}[{number}]"), wrong);
            }
        }
        (Kind::Scalar, Kind::Map) if entries.len() == 2 => {
            let [kind, value] = ["type", "value"].map(|name| json.0.value(entries[name]).into_owned());
            let found = single(tree, node);
            let expected = match kind.as_str() {
                "integer" => format!("integer {}", value.parse::<i128>().unwrap()),
                "float" => format!("float {:?}", value.parse::<f64>().unwrap()),
                "datetime" | "datetime-local" | "date-local" | "time-local" => format!("{kind} {}", one_time(&value)),
                _ => format!("{kind} {value}"),
            };
            if found != expected {
                wrong.push(format!("{path}: {found:?} should be {expected:?}"));
            }
        }
        kinds => wrong.push(format!("{path}: {kinds:?}")),
    }
}

fn single(tree: &Tree, node: NodeId) -> String {
    let text = tree.value(node);
    match tree.meaning_in_toml(node).unwrap() {
        Meaning::Text => format!("string {text}"),
        Meaning::Boolean(value) => format!("bool {value}"),
        Meaning::Integer(Some(number)) => format!("integer {number}"),
        Meaning::Float(number) => format!("float {:?}", number),
        Meaning::Date => {
            let (has_date, has_time) = (text.get(4..5) == Some("-"), text.contains(':'));
            let time = one_time(&text);
            let has_zone = time.ends_with('Z') || time.len() > 6 && time[time.len() - 6..].starts_with(['+', '-']);
            let kind = match (has_date, has_time) {
                (true, true) if has_zone => "datetime",
                (true, true) => "datetime-local",
                (true, false) => "date-local",
                _ => "time-local",
            };
            format!("{kind} {time}")
        }
        other => format!("{other:?} {text}"),
    }
}

/// `1979-05-27 07:32z` and `1979-05-27T07:32:00.000Z` are the same.
fn one_time(text: &str) -> String {
    let text = text.to_uppercase().replace(' ', "T");
    let Some(colon) = text.find(':') else { return text };
    let end = text[colon..].find(['Z', '+', '-']).map_or(text.len(), |at| colon + at);
    let (time, zone) = text.split_at(end);
    let (whole, part) = time.split_once('.').unwrap_or((time, ""));
    let seconds = if whole[colon..].matches(':').count() == 1 {
        ":00"
    } else {
        ""
    };
    let part = part.trim_end_matches('0');
    let point = if part.is_empty() { "" } else { "." };
    format!("{whole}{seconds}{point}{part}{zone}")
}

#[test]
fn every_file_is_read_or_refused() {
    let Some(folder) = suite::folder("TOML_TESTS") else {
        return;
    };
    let folder = folder.join("tests");
    let list = std::fs::read_to_string(folder.join("files-toml-1.1.0")).unwrap();
    let (mut valid, mut invalid, mut yaml, mut wrong) = (0, 0, Vec::new(), Vec::new());
    for name in list.lines().filter(|name| name.ends_with(".toml")) {
        let content = std::fs::read(folder.join(name)).unwrap();
        let text = String::from_utf8(content);
        if name.starts_with("invalid/") {
            invalid += 1;
            // the program refuses what is not UTF-8 before it reads it
            let Ok(text) = text else { continue };
            let tree = parse_named("a.toml", &text);
            if !tree.is_toml() {
                yaml.push(name);
            } else if tree.problems().is_empty() {
                wrong.push(format!("{name} is read although it is wrong"));
            }
            continue;
        }
        valid += 1;
        let text = text.unwrap();
        let tree = parse_named("a.toml", &text);
        if let Some(problem) = tree.problems().first() {
            wrong.push(format!("{name}: {problem}"));
            continue;
        }
        assert!(tree.is_toml() && tree.is_covered(), "{name}");
        if let Err(problem) = second_opinion::ask(&tree) {
            wrong.push(format!("{name}: {problem}"));
        }
        let expected = std::fs::read_to_string(folder.join(name.replace(".toml", ".json"))).unwrap();
        let expected = parse_only_json(&expected).valid().unwrap();
        let [found, expected] = [&tree, &expected].map(|tree| (tree, tree.documents()[0].root.unwrap()));
        differences(found, expected, name, &mut wrong);
    }
    println!("{valid} valid, {invalid} invalid, {} wrong", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    yaml.sort_unstable();
    assert_eq!(yaml, YAML);
    assert!(valid > 200 && invalid > 450, "{valid} valid, {invalid} invalid");
}
