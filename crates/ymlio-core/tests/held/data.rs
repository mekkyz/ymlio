//! Combining, showing and comparing loses or changes no value and no comment.

use super::*;
use ymlio_core::compare::{Data, compare};
use ymlio_core::lint::{Checked, Format, lint};
use ymlio_core::preview::Preview;
use ymlio_core::why::why;
use ymlio_core::{File, SplitBy, SplitOptions, combine, combine_documents, extend};

fn written_out(value: Option<&Value>) -> Option<String> {
    value.map_or(Some("null".into()), |value| WrittenOut::default().read(value))
}

/// Combines two texts in every way and checks everything that only reads them.
pub fn data(judges: &[Judge], input: &[u8]) {
    let Some(([], [one, two])) = parts::<0, 2>(input) else {
        return;
    };
    for text in [one, two] {
        reading(judges, text);
    }
    if yaml(one).problems().is_empty() && yaml(two).problems().is_empty() {
        below_their_names(judges, one, two);
        as_documents(judges, one, two);
        compared(one, two);
        compared(one, one);
    }
    let files = [File::text("a.txt", one), File::text("b.txt", two)];
    if let Ok(combined) = combine(&files) {
        assert_eq!(
            texts_of(&combined.text),
            [("a.txt".into(), one.into()), ("b.txt".into(), two.into())]
        );
    }
    let preview = Preview::new(one, two, 3);
    assert_eq!(preview.hunks.is_empty(), one == two, "{one:?} {two:?}");
}

/// The files in a combined text, with their names.
fn texts_of(text: &str) -> Vec<(String, String)> {
    let tree = yaml(text)
        .valid()
        .unwrap_or_else(|problem| panic!("{problem} in {text:?}"));
    let options = SplitOptions {
        by: SplitBy::Key,
        ..SplitOptions::default()
    };
    let plan = tree
        .plan_split(&options)
        .unwrap_or_else(|problem| panic!("{problem} in {text:?}"));
    plan.files()
        .iter()
        .map(|file| (file.name.clone(), file.part.text.clone()))
        .collect()
}

fn same_file(judges: &[Judge], before: &str, after: &str, what: &str) {
    for (judge, old) in fair(judges, before) {
        // an empty document has no data, and a note says that it is dropped
        let filled: Vec<&Value> = old.iter().filter(|value| value.data() != "null").collect();
        if filled.len() > 1 {
            assert_eq!(before, after, "several documents stay as they are, {what}");
            continue;
        }
        let Some(wanted) = written_out(filled.first().copied()) else {
            continue;
        };
        let new = documents(judge, after).unwrap_or_else(|| panic!("a judge cannot read {after:?}, {what}"));
        assert!(new.len() < 2 || before == after, "{what}");
        if new.len() > 1 {
            continue;
        }
        assert_eq!(
            written_out(new.first()),
            Some(wanted),
            "{before:?} became {after:?}, {what}"
        );
    }
    assert_eq!(
        comments(&yaml(before)),
        comments(&yaml(after)),
        "the comments of {before:?} in {after:?}, {what}"
    );
}

fn below_their_names(judges: &[Judge], one: &str, two: &str) {
    let files = [File::yaml("a.yml", one), File::yaml("b.yml", two)];
    let Ok(combined) = combine(&files) else { return };
    let what = format!("combined as {:?}", combined.text);
    let found = texts_of(&combined.text);
    assert_eq!(found.len(), 2, "{what}");
    for (file, (name, text)) in files.iter().zip(&found) {
        assert_eq!(file.name, *name, "{what}");
        same_file(judges, &file.text, text, &what);
    }
    let Ok(longer) = extend(&combined.text, &[File::yaml("c.yml", one)]) else {
        return;
    };
    let start = combined.text.trim_end_matches(['\n', '\r', ' ', '\t']);
    assert!(
        longer.text.starts_with(start),
        "{:?} is another text in {:?}",
        combined.text,
        longer.text
    );
    let found = texts_of(&longer.text);
    assert_eq!(found.len(), 3, "{:?}", longer.text);
    same_file(judges, one, &found[2].1, &format!("extended as {:?}", longer.text));
}

fn as_documents(judges: &[Judge], one: &str, two: &str) {
    let files = [File::yaml("a.yml", one), File::yaml("b.yml", two)];
    let Ok(combined) = combine_documents(&files) else {
        return;
    };
    let what = format!("{one:?} and {two:?} as documents: {:?}", combined.text);
    let readers = |text| fair(judges, text);
    for ((judge, first), (_, second)) in readers(one).into_iter().zip(readers(two)) {
        let new = documents(judge, &combined.text).unwrap_or_else(|| panic!("a judge cannot read it, {what}"));
        let data =
            |all: &[Value]| -> Option<Vec<String>> { all.iter().map(|one| WrittenOut::default().read(one)).collect() };
        let (Some(first), Some(second), Some(new)) = (data(&first), data(&second), data(&new)) else {
            continue;
        };
        let full = |all: Vec<String>| all.into_iter().filter(|data| data != "null").collect::<Vec<_>>();
        assert_eq!([full(first), full(second)].concat(), full(new), "{what}");
    }
    let mut all = [comments(&yaml(one)), comments(&yaml(two))].concat();
    all.sort();
    assert_eq!(all, comments(&yaml(&combined.text)), "{what}");
}

fn compared(one: &str, two: &str) {
    let (old, new) = (yaml(one), yaml(two));
    let (Ok(old_data), Ok(new_data)) = (Data::read(&old), Data::read(&new)) else {
        return;
    };
    let there = compare(&old_data, &new_data).differences;
    let back = compare(&new_data, &old_data).differences;
    assert_eq!(there.is_empty(), back.is_empty(), "{one:?} {two:?}: {there:?} {back:?}");
    let data = |text| -> Option<Vec<String>> {
        let all = documents(OURSELVES, text)?;
        all.iter().map(|one| WrittenOut::default().read(one)).collect()
    };
    if let (Some(old), Some(new)) = (data(one), data(two)) {
        assert!(
            old != new || there.is_empty(),
            "{one:?} and {two:?} are the same: {there:?}"
        );
    }
    for difference in there {
        let line = difference.to_string();
        assert!(!line.contains(|letter: char| letter.is_control()), "{line:?}");
    }
}

fn reading(judges: &[Judge], text: &str) {
    let tree = ymlio_core::parse(text);
    if let Ok(report) = lint(text.as_bytes(), &[]) {
        let mut last = 0;
        for finding in &report.findings {
            assert!(last <= finding.place.offset && finding.place <= finding.end, "{text:?}");
            last = finding.place.offset;
        }
        let mut files = [Checked {
            name: "a.yml".into(),
            findings: report.findings,
            likely: report.likely,
            values: report.values,
            details: Vec::new(),
        }];
        for format in Format::ALL {
            format.mark_lines(text, &mut files[0].findings);
            let written = format.write(&files);
            assert!(
                !written.contains(|letter: char| letter.is_control() && letter != '\n'),
                "{text:?}"
            );
        }
    }
    if !tree.problems().is_empty() || tree.is_template() {
        return;
    }
    let all = targets(&tree);
    for (judge, documents) in fair(judges, text) {
        let Some(data) = documents.iter().map(all_data).collect::<Option<Vec<_>>>() else {
            continue;
        };
        for target in &all {
            let wanted = data[target.document].iter().find(|(place, _)| *place == target.place);
            let what = format!("{} of {text:?}", target.path);
            let Ok(shown) = tree.get(target.document, &target.path) else {
                continue;
            };
            let found =
                super::documents(judge, &shown.text).unwrap_or_else(|| panic!("a judge cannot read {shown:?}, {what}"));
            assert_eq!(
                written_out(found.first()).as_ref(),
                wanted.map(|(_, data)| data),
                "{shown:?}, {what}"
            );
            let told = why(&tree, target.document, &target.path).map(|why| why.to_string());
            assert!(told.is_ok_and(|told| !told.contains('\x1b')), "{what}");
        }
    }
}
