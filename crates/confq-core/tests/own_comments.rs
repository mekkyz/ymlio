//! No comment that is shown has a value in it. Random files have many old values in their comments, and all of them are known here.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

#[path = "held/random.rs"]
mod random;

use confq_core::{Kind, Language, NodeId, Path, Step, Tree};
use random::{Numbers, start};

const OLD: &[&str] = &[
    "swordfish",
    "Swordfish2",
    "sword-fish",
    "sword_fish.77",
    "sword fish",
    "never sell a swordfish",
    "do not eat swordfish, please",
    "c3dvcmRmaXNoLXN3b3JkZmlzaA==",
    "https://ada:swordfish@example.org/x",
    "ada:swordfish",
    "swordfish!",
    "$swordfish",
];

/// `KEY` and `OLD` stand for a name and an old value. Each one could be a line of a file, or stand behind a value.
const ABOVE: &[&str] = &[
    "# KEY: OLD",
    "#KEY: OLD",
    "# KEY=OLD",
    "# export KEY=OLD",
    "# KEY = \"OLD\"",
    "# KEY = 'OLD'",
    "# \"KEY\": \"OLD\",",
    "# - OLD",
    "#- OLD",
    "#   - KEY: OLD",
    "# - \"OLD\"",
    "# \"OLD\",",
    "# 'OLD'",
    "# [OLD, b]",
    "# {KEY: OLD}",
    "# KEY: [a, OLD]",
    "# KEY: |\n#   OLD",
    "# KEY: >-\n#   a\n#\n#   OLD",
    "# KEY:\n#   OLD",
    "# KEY:\n#   - a\n#   - OLD",
    "# KEY = \"\"\"\n# OLD\n# \"\"\"",
    "# KEY = <<EOT\n# OLD\n# EOT",
    "# KEY=\"a\n# OLD\"",
    "# KEY=a \\\n# OLD",
    "# KEY \"OLD\" {",
    "# old: OLD",
    "# was OLD",
    "# old value: OLD",
    "# the password is OLD",
    "# token OLD",
    "# TODO: KEY=OLD",
    "# never change this: KEY: OLD",
    "# do not use KEY=OLD here",
    "# --- KEY: OLD ---",
    "# KEY: a # OLD",
];

const BESIDE: &[&str] = &[
    "# KEY: OLD",
    "# KEY=OLD",
    "# was OLD",
    "# old: OLD",
    "# \"OLD\"",
    "# - OLD",
    "# password OLD",
];

const HARMLESS: &[&str] = &[
    "# never less than 3",
    "# the first of two",
    "# --- Web ---",
    "",
    "#",
    "# do not edit this",
    "# TODO",
];

const KEYS: &[&str] = &[
    "port", "name", "user", "image", "a-b", "x.y", "PORT", "url", "note", "list",
];

fn commented(numbers: &mut Numbers, forms: &[&'static str], mark: &str) -> String {
    let (key, old) = (numbers.pick(KEYS), numbers.pick(OLD));
    let line = numbers.pick(forms).replace("KEY", key).replace("OLD", old);
    // a comment has the mark of its language
    let lines: Vec<String> = line.split('\n').map(|line| line.replacen('#', mark, 1)).collect();
    lines.join("\n")
}

fn random_file(numbers: &mut Numbers, name: &str) -> String {
    let mark = match name {
        "a.ini" => numbers.pick(&["#", ";"]),
        "a.jsonc" => "//",
        "a.tf" => numbers.pick(&["#", "//"]),
        _ => "#",
    };
    let is_json = name.ends_with(".jsonc");
    let mut text = String::from(if is_json { "{\n" } else { "" });
    if name == "a.ini" {
        text.push_str("[web]\n");
    }
    for number in 0..2 + numbers.below(5) {
        for _ in 0..numbers.below(3) {
            let above = match numbers.below(3) {
                0 => numbers.pick(HARMLESS).replacen('#', mark, 1),
                _ => commented(numbers, ABOVE, mark),
            };
            text.push_str(&(above + "\n"));
        }
        let key = format!("k{number}");
        let line = match name {
            "a.yml" if numbers.below(3) == 0 => format!("{key}: {{a: 1, b: [2, 3]}}"),
            "a.yml" => format!("{key}: 1"),
            "a.jsonc" => format!("\"{key}\": {{\"a\": [1, 2]}},"),
            ".env" | "a.ini" => format!("{key}=1"),
            _ => format!("{key} = [1, 2]"),
        };
        let beside = match numbers.below(3) {
            0 => format!(" {}", commented(numbers, BESIDE, mark)),
            _ => String::new(),
        };
        text.push_str(&format!("{line}{beside}\n"));
    }
    if is_json {
        text.push_str("\"end\": 1\n}\n");
    }
    text
}

fn all_paths(tree: &Tree, node: NodeId, path: &Path, found: &mut Vec<Path>) {
    found.push(path.clone());
    let below: Vec<(Step, NodeId)> = match tree.node(node).kind {
        Kind::Map => tree
            .entries(node)
            .map(|(key, value)| (Step::Key(tree.value(key).into_owned()), value))
            .collect(),
        _ => tree
            .children(node)
            .enumerate()
            .map(|(number, item)| (Step::Index(number), item))
            .collect(),
    };
    for (step, value) in below {
        all_paths(tree, value, &path.join(step), found);
    }
}

#[test]
fn no_shown_comment_has_an_old_value_in_it() {
    let mut numbers = Numbers(start() + 17);
    let (mut shown, mut hidden) = (0, 0);
    for round in 0..3000 {
        let name = ["a.yml", "a.yml", "a.jsonc", "a.toml", "a.tf", ".env", "a.ini"][round % 7];
        let text = random_file(&mut numbers, name);
        let tree = Language::of_name(name).parse(&text);
        assert!(tree.problems().is_empty(), "{name}: {:?}\n{text}", tree.problems());
        let mut paths = Vec::new();
        all_paths(&tree, tree.documents()[0].root.unwrap(), &Path::default(), &mut paths);
        for path in paths {
            let own = tree.own_comments(0, &path);
            for comment in own.iter().chain(&tree.bans_around(0, &path)) {
                let Some(text) = &comment.text else {
                    hidden += 1;
                    continue;
                };
                shown += 1;
                let lower = text.to_lowercase();
                let has_old = ["sword", "fish", "c3dv"].iter().any(|part| lower.contains(part));
                assert!(!has_old, "{path} in {name} shows {text}\n{}", tree.text());
            }
        }
    }
    assert!(shown > 5000 && hidden > 5000, "{shown} shown, {hidden} hidden");
}
