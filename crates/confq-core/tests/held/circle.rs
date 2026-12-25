//! A split loses nothing, and putting a part back changes only its place.

use super::*;
use confq_core::{File, PartChange, Plan, PutBackOptions, SplitBy, SplitOptions};

/// The data of a node given by its path, aliases expanded.
fn data_at(all: &[AllData], document: usize, place: &[usize]) -> Option<String> {
    let found = all.get(document)?.iter().find(|(other, _)| other == place);
    found.map(|(_, data)| data.clone())
}

fn read_all(documents: &[Value]) -> Option<Vec<AllData>> {
    documents.iter().map(all_data).collect()
}

/// The data of a text with a single value. `None` if the judge cannot read it.
fn one(judge: Judge, text: &str) -> Option<String> {
    match documents(judge, text)?.as_slice() {
        [] => Some("null".into()),
        [value] => WrittenOut::default().read(value),
        _ => None,
    }
}

/// With mixed line breaks, a change can also change which kind new lines get.
fn kinds_of_breaks(text: &str) -> usize {
    let rest = text.replace("\r\n", "");
    let has = [text.len() > rest.len(), rest.contains('\n'), rest.contains('\r')];
    has.into_iter().filter(|has| *has).count()
}

/// The place that a part comes from.
fn place_of(all: &[Target], document: usize, path: &Path) -> Option<Vec<usize>> {
    let target = all
        .iter()
        .find(|target| target.document == document && target.path == *path);
    target.map(|target| target.place.clone())
}

fn files_of(plan: &Plan) -> Vec<File> {
    let file = |file: &confq_core::PlannedFile| File {
        is_text: file.mark.is_some(),
        ..File::yaml(&file.name, &file.part.text)
    };
    plan.files().iter().map(file).collect()
}

/// Splits a text and puts it back: unchanged, with a changed part, with a new one and without one.
pub fn circle(judges: &[Judge], input: &[u8]) {
    let Some(([how, which], [value, text])) = parts::<2, 2>(input) else {
        return;
    };
    let Ok(tree) = yaml(text).valid() else { return };
    let all = targets(&tree);
    let by = [SplitBy::Auto, SplitBy::Key, SplitBy::Document][how % 3];
    let at = (how / 3)
        .checked_sub(1)
        .and_then(|number| all.get(number))
        .map(|target| target.path.clone());
    let split = SplitOptions {
        by,
        at: at.as_ref(),
        ..SplitOptions::default()
    };
    let Ok(plan) = tree.plan_split(&split) else { return };
    let files = files_of(&plan);
    let folders = plan.folders().to_vec();
    let options = PutBackOptions {
        split,
        folders: &folders,
        deletes_missing: false,
    };
    check_parts(judges, text, &plan, &all);
    let is_told = plan.notes().any(|note| note.message.contains("comment"));
    let has_only_parts = folders.is_empty() && files.iter().all(|file| !file.is_text);
    if at.is_none() && !files.is_empty() && !is_told && has_only_parts {
        let found = files.iter().flat_map(|file| comments(&yaml(&file.text)));
        none_is_lost(
            &comments(&tree),
            &found.collect::<Vec<_>>(),
            &format!("in the parts of {text:?}"),
        );
    }
    let back = tree
        .put_back(&files, &options)
        .unwrap_or_else(|problem| panic!("the same parts do not go back: {problem}, {by:?} {at:?}\n{text:?}"));
    assert_eq!(
        back.changed.text, text,
        "the same parts give another text, {by:?} {at:?}"
    );
    assert!(back.parts.is_empty(), "{:?} in {text:?}", back.parts);
    if files.is_empty() {
        return;
    }
    change_a_part(judges, text, &tree, &files, &options, which, value);
    add_a_part(judges, text, &tree, &files, &options, value);
    remove_a_part(judges, text, &tree, &files, &options, which);
}

fn check_parts(judges: &[Judge], text: &str, plan: &Plan, all: &[Target]) {
    for (number, (judge, documents)) in fair(judges, text).into_iter().enumerate() {
        let Some(data) = read_all(&documents) else { continue };
        for file in plan.files().iter().filter(|file| file.mark.is_none()) {
            let Some(place) = place_of(all, file.part.document, &file.part.path) else {
                continue;
            };
            let what = format!("{} of {text:?}\nis {:?}\njudge {number}", file.name, file.part.text);
            let found = documents_or_fail(judge, &file.part.text, &what);
            assert_eq!(Some(found), data_at(&data, file.part.document, &place), "{what}");
        }
    }
}

fn documents_or_fail(judge: Judge, text: &str, what: &str) -> String {
    one(judge, text).unwrap_or_else(|| panic!("a judge cannot read a part, {what}"))
}

/// All data outside of one place is unchanged.
fn rest_stays(old: &[Value], new: &[Value], document: usize, place: &[usize], what: &str) {
    let (Some(old), Some(new)) = (read_all(old), read_all(new)) else {
        return;
    };
    assert_eq!(old.len(), new.len(), "{what}");
    for (number, (old, new)) in old.iter().zip(&new).enumerate() {
        for (other, data) in old {
            let is_related = number == document && (other.starts_with(place) || place.starts_with(other));
            if !is_related {
                let now = new.iter().find(|(one, _)| one == other).map(|(_, data)| data);
                assert_eq!(
                    now,
                    Some(data),
                    "another value changed at {other:?} in document {number}, {what}"
                );
            }
        }
    }
}

/// Leaves out tags that give a value the type that it has anyway.
fn without_idle_tags(data: &str) -> String {
    let data = data.replace("!<!> ", "").replace("!<tag:yaml.org,2002:map> {", "{");
    let data = data.replace("!<tag:yaml.org,2002:seq> [", "[");
    data.replace("!<tag:yaml.org,2002:str> \"", "Text \"")
}

fn change_a_part(
    judges: &[Judge],
    text: &str,
    tree: &Tree,
    files: &[File],
    options: &PutBackOptions,
    which: usize,
    value: &str,
) {
    let which = which % files.len();
    let mut files = files.to_vec();
    files[which].text = value.to_string();
    let Ok(back) = tree.put_back(&files, options) else {
        return;
    };
    let after = &back.changed.text;
    let what = format!("{} became {value:?} in\n{text:?}\nbecame\n{after:?}", files[which].name);
    let after_tree = yaml(after);
    assert!(after_tree.problems().is_empty(), "the text is broken, {what}");
    let is_old_somewhere =
        back.changed.notes.iter().any(|note| {
            note.message.contains("still has an old value") || note.message.contains("gets the new value too")
        });
    let plan = tree.plan_split(&options.split).unwrap();
    let part = &plan.files()[which].part;
    let Some(place) = place_of(&targets(tree), part.document, &part.path) else {
        return;
    };
    if !files[which].is_text {
        for (number, (judge, old)) in fair(judges, text).into_iter().enumerate() {
            let what = format!("{what}\njudge {number}");
            let Some(wanted) = one(judge, value).filter(|_| !(judge.has_other_rules)(value)) else {
                continue;
            };
            let new = documents(judge, after).unwrap_or_else(|| panic!("a judge cannot read the new text, {what}"));
            if read_all(&old).is_none() {
                continue;
            }
            let found = read_all(&new).and_then(|all| data_at(&all, part.document, &place));
            if back.parts.is_empty() {
                let found = found.as_deref().map(without_idle_tags);
                assert_eq!(found, Some(without_idle_tags(&wanted)), "nothing changed, {what}");
            } else {
                assert_eq!(found, Some(wanted), "{what}");
            }
            if !is_old_somewhere {
                rest_stays(&old, &new, part.document, &place, &what);
            }
        }
        none_is_lost(&comments(&yaml(value)), &comments(&after_tree), &what);
    }
    // a document is named after its content, so a changed one can get another name
    let names = |tree: &Tree| -> Option<Vec<String>> {
        let plan = tree.plan_split(&options.split).ok()?;
        Some(plan.files().iter().map(|file| file.name.clone()).collect())
    };
    if names(&after_tree) != names(tree) || kinds_of_breaks(after) > 1 {
        return;
    }
    let again = match after_tree.put_back(&files, options) {
        Ok(again) => again,
        // the change can give an alias its missing anchor
        Err(problem) if is_old_somewhere && problem.code == "unknown-alias" => return,
        Err(problem) => panic!("the same parts do not go back a second time: {problem}, {what}"),
    };
    // a comment behind `...` belongs to the next document at first, and moves to its own one
    let is_behind_the_end = yaml(value).documents().iter().any(|document| document.has_end_mark) && value.contains('#');
    if !is_old_somewhere && !is_behind_the_end {
        assert_eq!(again.changed.text, *after, "a second time, {what}");
    }
}

fn add_a_part(judges: &[Judge], text: &str, tree: &Tree, files: &[File], options: &PutBackOptions, value: &str) {
    let mut files = files.to_vec();
    let name = "zz-new.yml";
    if files.iter().any(|file| file.name == name) {
        return;
    }
    files.push(File::yaml(name, value));
    let Ok(back) = tree.put_back(&files, options) else {
        return;
    };
    let after = &back.changed.text;
    let what = format!("a new part {value:?} in\n{text:?}\nbecame\n{after:?}");
    assert!(yaml(after).problems().is_empty(), "the text is broken, {what}");
    let [part] = &*back.parts else {
        panic!("{:?}, {what}", back.parts);
    };
    let place = place_of(&targets(&yaml(after)), part.document, &part.path);
    let place = place.unwrap_or_else(|| panic!("there is nothing at {:?}, {what}", part.path));
    for (judge, old) in fair(judges, text) {
        let Some(wanted) = one(judge, value).filter(|_| !(judge.has_other_rules)(value)) else {
            continue;
        };
        let new = documents(judge, after).unwrap_or_else(|| panic!("a judge cannot read the new text, {what}"));
        let (Some(old), Some(new)) = (read_all(&old), read_all(&new)) else {
            continue;
        };
        assert_eq!(
            data_at(&new, part.document, &place),
            Some(wanted),
            "the new part, {what}"
        );
        // collections that do not contain the new entry stay as they are
        for (number, old) in old.iter().enumerate() {
            let singles = old
                .iter()
                .filter(|(place, data)| !place.is_empty() && !data.starts_with(['{', '[', '!']));
            for (place, data) in singles.filter(|(_, data)| data != "null") {
                let now = new.get(number).and_then(|new| new.iter().find(|(one, _)| one == place));
                assert_eq!(
                    now.map(|(_, data)| data),
                    Some(data),
                    "another value changed at {place:?}, {what}"
                );
            }
        }
    }
    none_is_lost(&comments(tree), &comments(&yaml(after)), &what);
}

fn remove_a_part(judges: &[Judge], text: &str, tree: &Tree, files: &[File], options: &PutBackOptions, which: usize) {
    let which = which % files.len();
    let mut files = files.to_vec();
    let gone = files.remove(which);
    assert!(
        tree.put_back(&files, options).is_err(),
        "nobody said that {} is missing",
        gone.name
    );
    let options = PutBackOptions {
        deletes_missing: true,
        ..*options
    };
    let Ok(back) = tree.put_back(&files, &options) else {
        return;
    };
    let after = &back.changed.text;
    let what = format!("{} is gone in\n{text:?}\nbecame\n{after:?}", gone.name);
    assert!(yaml(after).problems().is_empty(), "the text is broken, {what}");
    let (first, folders) = back.parts.split_first().expect("nothing was removed");
    assert_eq!(first.name, gone.name, "{what}");
    // a folder goes with its last file, which can be outside of it: `..` in `a/b/` is the file `a`
    let is_around = |part: &PartChange| part.name.ends_with('/') && first.path.steps().starts_with(part.path.steps());
    assert!(folders.iter().all(is_around), "{:?}, {what}", back.parts);
    for (judge, _) in fair(judges, text) {
        assert!(
            documents(judge, after).is_some(),
            "a judge cannot read the new text, {what}"
        );
    }
    let mut left = Vec::new();
    for file in files.iter().filter(|file| !file.is_text) {
        left.extend(comments(&yaml(&file.text)));
    }
    if plan_has_all_comments(tree, &options) {
        none_is_lost(&left, &comments(&yaml(after)), &what);
    }
}

fn plan_has_all_comments(tree: &Tree, options: &PutBackOptions) -> bool {
    let plan = tree.plan_split(&options.split).unwrap();
    plan.notes().next().is_none()
}
