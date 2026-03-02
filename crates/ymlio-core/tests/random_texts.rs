//! Promises that hold for every text, checked with pseudorandom texts.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use ymlio_core::compare::{Data, What, compare};
use ymlio_core::lint::{Checked, Format, lint};
use ymlio_core::preview::Preview;
use ymlio_core::suggest::paths;
use ymlio_core::why::why;
use ymlio_core::{
    Changed, Editor, File, Kind, NodeId, Path, PutBackOptions, SetOptions, SplitBy, SplitOptions, Step, Tree, combine,
    combine_documents, extend, parse,
};

struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    fn pick(&mut self, parts: &[&'static str]) -> &'static str {
        parts[self.below(parts.len())]
    }
}

const WORDS: &[&str] = &[
    "a",
    "b",
    "name",
    "version",
    "no",
    "'no'",
    "\"on\"",
    "1.10",
    "007",
    "12:30",
    "1e3",
    "~",
    "",
    "*x",
    "*y",
    "&x 1",
    "&y {a: 1}",
    "&x [1, *x]",
    "{<<: *y, b: 2}",
    "[a, b]",
    "{name: a, v: 1}",
    "!t a",
    "!!int 1",
    "!!str 1",
    "#fff",
    "\"\\e\\u200b\"",
    "x\u{200b}",
    "\u{a0}",
    "{{ x }}",
    "{{- x }}",
    "'",
    "\"",
    "[",
    "}",
    "ö",
    "2001-01-01",
    "1_0",
    "@",
];

const JOINTS: &[&str] = &[
    "\n",
    "\n",
    "\n",
    "\r\n",
    ": ",
    ": ",
    ": ",
    ":\n  ",
    "\n  ",
    "\n- ",
    "- ",
    ", ",
    " # ",
    " # ymlio: ignore lost-zero\n",
    "\n---\n",
    "\n<<: ",
    ": |\n  ",
    "\t",
    "\u{2028}",
    "\r",
    "\u{feff}",
];

fn random_text(numbers: &mut Numbers) -> String {
    let mut text = String::new();
    for _ in 0..1 + numbers.below(12) {
        text.push_str(numbers.pick(WORDS));
        text.push_str(numbers.pick(JOINTS));
    }
    text
}

/// Valid more often than purely random text.
fn random_map(numbers: &mut Numbers) -> String {
    let mut text = String::from("base: &y {a: 1, name: base}\nx: &x no\n");
    for key in ["a", "'1'", "1", "list", "on"] {
        match numbers.below(4) {
            0 => {}
            1 => text.push_str(&format!("{key}: [{}, {}]\n", numbers.pick(WORDS), numbers.pick(WORDS))),
            _ => text.push_str(&format!("{key}: {}\n", numbers.pick(WORDS))),
        }
    }
    text
}

/// All paths of a document, aliases not followed.
fn all_paths(tree: &Tree) -> Vec<Path> {
    let Some(root) = tree.documents().first().and_then(|document| document.root) else {
        return Vec::new();
    };
    let mut found = vec![Path::default()];
    let mut open: Vec<(NodeId, Path)> = vec![(root, Path::default())];
    while let Some((node, path)) = open.pop() {
        let children: Vec<_> = match tree.node(node).kind {
            Kind::Map => tree
                .entries(node)
                .map(|(key, value)| (Step::Key(tree.value(key).into_owned()), value))
                .collect(),
            _ => tree
                .children(node)
                .enumerate()
                .map(|(index, item)| (Step::Index(index), item))
                .collect(),
        };
        for (step, child) in children {
            let path = path.join(step);
            found.push(path.clone());
            // the keys behind aliases and merge keys
            found.push(path.join(Step::Key("a".into())));
            open.push((child, path));
        }
    }
    found
}

#[test]
fn every_text_can_be_checked_and_explained() {
    let mut numbers = Numbers(3);
    let mut explained = 0;
    for round in 0..12_000 {
        let text = if round % 2 == 0 {
            random_text(&mut numbers)
        } else {
            random_map(&mut numbers)
        };
        let tree = parse(&text);
        if let Ok(report) = lint(text.as_bytes(), &[]) {
            let mut last = 0;
            for finding in &report.findings {
                assert!(last <= finding.place.offset && finding.place <= finding.end, "{text:?}");
                assert_eq!(finding.place, tree.place(finding.place.offset as u32), "{text:?}");
                assert_eq!(finding.end, tree.place(finding.end.offset as u32), "{text:?}");
                assert!(
                    finding.message.ends_with('.') && finding.fix.ends_with('.'),
                    "{finding:?}"
                );
                last = finding.place.offset;
            }
            let count = report.findings.len();
            let checked = [Checked {
                name: "a.yml".into(),
                findings: report.findings,
                likely: report.likely,
                values: report.values,
                details: Vec::new(),
            }];
            assert_eq!(Format::Text.write(&checked).lines().count(), count, "{text:?}");
            assert_eq!(Format::GitHub.write(&checked).lines().count(), count, "{text:?}");
        }
        if !tree.problems().is_empty() {
            continue;
        }
        for path in all_paths(&tree) {
            match (tree.find(0, &path), why(&tree, 0, &path)) {
                (Ok(found), Ok(why)) => {
                    let value = tree.resolve(found.value).unwrap();
                    assert_eq!(why.place, tree.place(tree.node(value).span.start), "{text:?} {path}");
                    assert_eq!(
                        why.way.is_empty(),
                        found.alias.is_none() && value == found.value,
                        "{text:?} {path}"
                    );
                    assert!(!why.to_string().contains('\x1b'));
                    explained += 1;
                }
                (Err(_), Err(_)) => {
                    for path in paths(&tree, 0, &path) {
                        assert!(tree.find(0, &path).is_ok(), "{text:?} {path}");
                    }
                }
                // the path leads to an alias without an anchor
                (Ok(found), Err(problem)) => {
                    assert_eq!(problem.code, "unknown-alias", "{text:?} {path}");
                    assert!(tree.resolve(found.value).is_err());
                }
                (found, why) => panic!("{text:?} {path}: {found:?} {why:?}"),
            }
        }
    }
    assert!(explained > 30_000, "only {explained} paths were explained");
}

#[test]
fn every_pair_of_texts_can_be_compared() {
    let mut numbers = Numbers(5);
    let mut valid_map = || {
        loop {
            let text = random_map(&mut numbers);
            if Data::read(&parse(&text)).is_ok() {
                return text;
            }
        }
    };
    for _ in 0..4_000 {
        let (old, new) = (valid_map(), valid_map());
        let (old_tree, new_tree) = (parse(&old), parse(&new));
        assert!(Preview::new(&old, &new, 3).hunks.is_empty() == (old == new));
        let (old_data, new_data) = (Data::read(&old_tree).unwrap(), Data::read(&new_tree).unwrap());
        assert!(compare(&old_data, &old_data).differences.is_empty(), "{old:?}");
        let there = compare(&old_data, &new_data).differences;
        let back = compare(&new_data, &old_data).differences;
        assert_eq!(there.is_empty(), back.is_empty(), "{old:?} {new:?}");
        for difference in &there {
            if let What::Changed { old: one, new: two } = &difference.what {
                assert_ne!(one.text, two.text, "{old:?} {new:?}");
            }
            let line = difference.to_string();
            assert!(!line.contains(['\n', '\r', '\x1b', '\u{200b}']), "{line:?}");
        }
    }
}

#[test]
fn every_repair_of_a_random_text_holds_its_promise() {
    let mut numbers = Numbers(11);
    let mut count = 0;
    for _ in 0..150 {
        let mut text = String::new();
        for _ in 0..numbers.below(24) {
            text.push_str(numbers.pick(WORDS));
            text.push_str(numbers.pick(JOINTS));
        }
        let repairs = parse(&text).repairs();
        assert!(repairs.len() <= 3);
        for repair in repairs {
            count += 1;
            let tree = parse(&repair.text);
            assert!(tree.problems().is_empty() && repair.text != text, "{text:?}");
            assert!(
                tree.is_template() || ymlio_core::second_opinion::ask(&tree).is_ok(),
                "{text:?}"
            );
            assert!(!repair.causes.is_empty() && repair.causes.len() <= 5);
            for cause in &repair.causes {
                let place = cause.place.unwrap();
                assert!(
                    text.is_char_boundary(place.offset) && place.offset <= text.len(),
                    "{text:?}"
                );
            }
        }
    }
    assert!(count > 80, "{count}");
}

const SEEDS: &[&str] = &[
    "# top\na: &x 1 # one\nb:\n  - *x\n  - {c: [1, 'two'], <<: {d: e}}\nt: |+\n  text\n\nf.txt:\n  __RAW: |\n    raw\n",
    "a: 1\n---\n%TAG !e! tag:e,1:\n---\nb: !e!t {c: \"x\\n\"}\n...\n# c\n--- >-\n  folded\n  text\n",
    "{{- if .x }}\na: {{ .y }}\nb:\n  - c: 1\n{{- end }}\nd: |\n  x\n{{ z }}\n",
    "? a\n: - - 1\n  - ? b\n? c\n\u{FEFF}d: 'it''s\n  long'\r\ne:\r\n  f: \"\\u00e4\"\r\n",
    "conf/:\n  a.yml: 1\n  b/: {}\n/x: 2\n./y: ~\n",
];

const PIECES: &[&str] = &[
    "\n", " ", "\t", "\r", "#", ":", "-", "- ", "? ", "|", ">-", "|2", "[", "]", "{", "}", ",", "&x ", "*x", "*y", "'",
    "\"", "\\", "!t ", "%", "---\n", "...\n", "<<: ", "{{ x }}", "{%", "\u{FEFF}", "ä", "\u{2028}", "  ", "~",
    "__RAW: x",
];

fn damaged_text(numbers: &mut Numbers) -> String {
    let mut text: Vec<char> = numbers.pick(SEEDS).chars().collect();
    for _ in 0..=numbers.below(4) {
        let start = numbers.below(text.len() + 1);
        let end = (start + numbers.below(6)).min(text.len());
        let piece = numbers.pick(PIECES).chars();
        match numbers.below(3) {
            0 => drop(text.splice(start..end, [])),
            1 => drop(text.splice(start..start, piece)),
            _ => drop(text.splice(start..end, piece)),
        }
    }
    text.into_iter().collect()
}

/// A change may leave an old mistake in the file, but it adds none that keeps programs from reading it.
fn is_readable_as_before(before: &str, changed: &Changed) {
    let mistakes = |text: &str| {
        let report = lint(text.as_bytes(), &[]).unwrap_or_default();
        report.findings.iter().filter(|finding| finding.rule.is_error()).count()
    };
    assert!(
        mistakes(&changed.text) <= mistakes(before),
        "{before:?} became {:?}",
        changed.text
    );
}

/// Checks that every function returns, and that every result can be read.
fn use_everything(text: &str, other: &str) {
    let file = File::yaml("a.yml", text);
    for combined in [
        combine(&[file.clone(), File::text("b.txt", other)]),
        combine_documents(&[file.clone(), File::yaml("c.yml", other)]),
    ] {
        combined.iter().for_each(|changed| is_readable_as_before("", changed));
    }
    let extended = extend(other, std::slice::from_ref(&file));
    extended
        .iter()
        .for_each(|changed| is_readable_as_before(other, changed));
    let tree = parse(text);
    let paths = [
        "",
        "a",
        "b",
        "b[0]",
        "b[1].c[1]",
        "b[+]",
        "new",
        "/a",
        "/b/0",
        "/b/-",
        "t",
        "d",
        "[0]",
        "x.y.z",
        "\"f.txt\".__RAW",
    ];
    for path in paths.iter().filter_map(|path| path.parse::<Path>().ok()) {
        for number in 0..=tree.documents().len() {
            let _ = tree.get(number, &path);
            let _ = tree.edit_text(number, &path);
            let Ok(mut editor) = Editor::new(&tree) else { continue };
            let before = editor.text().to_string();
            for value in ["1", other, "|\n  x"] {
                let options = SetOptions {
                    creates_path: true,
                    ..SetOptions::default()
                };
                let (mut set, mut replaced) = (editor.clone(), editor.clone());
                if set.set(number, &path, value, options).is_ok() {
                    set.finish()
                        .iter()
                        .for_each(|changed| is_readable_as_before(text, changed));
                }
                if replaced.replace(number, &path, value).is_ok() {
                    let replaced = replaced.finish();
                    replaced.iter().for_each(|changed| is_readable_as_before(text, changed));
                }
            }
            if editor.delete(number, &path).is_err() {
                assert_eq!(editor.text(), before, "a refused step has to change nothing");
            }
        }
        let _ = tree.choose_document(&path, None);
    }
    for by in [SplitBy::Auto, SplitBy::Key, SplitBy::Document] {
        let split = SplitOptions {
            by,
            ..SplitOptions::default()
        };
        let Ok(plan) = tree.plan_split(&split) else { continue };
        let mut files: Vec<File> = plan
            .files()
            .iter()
            .map(|file| File {
                is_text: file.mark.is_some(),
                ..File::yaml(&file.name, &file.part.text)
            })
            .collect();
        let folders = plan.folders().to_vec();
        let options = PutBackOptions {
            split,
            folders: &folders,
            deletes_missing: true,
        };
        if let Ok(back) = tree.put_back(&files, &options) {
            assert_eq!(back.changed.text, text, "the same parts have to give the same text");
        }
        if let Some(first) = files.first_mut() {
            first.text = other.into();
        }
        files.push(File::yaml("new.yml", other));
        let back = tree.put_back(&files, &options);
        back.iter().for_each(|back| is_readable_as_before(text, &back.changed));
        files.pop();
        files.pop();
        let back = tree.put_back(&files, &options);
        back.iter().for_each(|back| is_readable_as_before(text, &back.changed));
    }
}

#[test]
fn no_text_can_stop_the_library() {
    let mut numbers = Numbers(1);
    for _ in 0..400 {
        let (text, other) = (damaged_text(&mut numbers), damaged_text(&mut numbers));
        let result = std::panic::catch_unwind(|| use_everything(&text, &other));
        assert!(result.is_ok(), "{text:?} stops it with {other:?}");
    }
}
