//! Runs <https://github.com/json-patch/json-patch-tests> if `JSON_PATCH_TESTS` names its folder.
#![cfg(feature = "second-opinion")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

mod suite;

use confq_core::compare::{Data, compare};
use confq_core::{Editor, Kind, Path, Step, Tree, parse};

const COMMENT: &str = "# this comment must stay\n";

fn part(tree: &Tree, case: usize, key: &str) -> Option<String> {
    let path = Path::from_iter([Step::Index(case), Step::Key(key.into())]);
    tree.get(0, &path).ok().map(|shown| shown.text)
}

fn differences(one: &str, two: &str) -> Vec<String> {
    let (one, two) = (parse(one), parse(two));
    let report = compare(&Data::read(&one).unwrap(), &Data::read(&two).unwrap());
    report.differences.iter().map(ToString::to_string).collect()
}

#[test]
fn every_case_gives_its_result_or_is_refused() {
    let Some(folder) = suite::folder("JSON_PATCH_TESTS") else {
        return;
    };
    let (mut right, mut refused) = (0, 0);
    for file in ["spec_tests.json", "tests.json"] {
        let text = std::fs::read_to_string(folder.join(file)).unwrap();
        let tree = parse(&text).valid().unwrap();
        let root = tree.documents()[0].root.unwrap();
        assert_eq!(tree.node(root).kind, Kind::List);
        for case in 0..tree.children(root).count() {
            let (Some(document), Some(patch)) = (part(&tree, case, "doc"), part(&tree, case, "patch")) else {
                continue;
            };
            if part(&tree, case, "disabled").is_some() {
                continue;
            }
            let name = format!("case {case} of {file}: {patch} on {document}");
            let before = format!("{COMMENT}{document}\n");
            let before_tree = parse(&before).valid().unwrap();
            let mut editor = Editor::new(&before_tree).unwrap();
            let result = editor.patch(0, &patch).map(|editor| editor.text().to_string());
            let expected = part(&tree, case, "expected");
            if part(&tree, case, "error").is_some() {
                assert!(result.is_err(), "{name} has to be refused and gives {result:?}");
                assert_eq!(editor.text(), before, "{name}");
                refused += 1;
                continue;
            }
            let after = result.unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert!(after.starts_with(COMMENT), "{name}: {after:?}");
            if let Some(expected) = expected {
                assert_eq!(differences(&after, &expected), [""; 0], "{name}: {after:?}");
            }
            editor.finish().unwrap();
            right += 1;
        }
    }
    println!("{right} right, {refused} refused");
    assert!(right > 70 && refused > 30, "{right} right, {refused} refused");
}
