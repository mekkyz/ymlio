//! Finds the place of an own change in a text that somebody else has changed meanwhile.

use ymlio_core::{Kind, NodeId, Path, Step, Tree, same_value};

/// The same place in the new text. `None` if it is not certain, for example because an item of a list is like another one.
pub(super) fn place_in_new(old: &Tree, new: &Tree, document: usize, path: &Path) -> Option<(usize, Path)> {
    let in_new = document_in_new(old, new, document)?;
    let (mut old_path, mut new_path) = (Path::default(), Path::default());
    for step in path.steps() {
        let next = match step {
            Step::Index(index) => {
                let list = |tree: &Tree, document, path: &Path| {
                    let found = tree.find(document, path).ok()?;
                    let list = tree.resolve(found.value).ok()?;
                    (tree.node(list).kind == Kind::List).then(|| tree.children(list).collect::<Vec<_>>())
                };
                let (old_items, new_items) = (list(old, document, &old_path)?, list(new, in_new, &new_path)?);
                Step::Index(item_in_new((old, &old_items), (new, &new_items), *index)?)
            }
            other => other.clone(),
        };
        old_path = old_path.join(step.clone());
        new_path = new_path.join(next);
    }
    Some((in_new, new_path))
}

/// By its kind and name, or by its content.
fn document_in_new(old: &Tree, new: &Tree, document: usize) -> Option<usize> {
    let count = |tree: &Tree| tree.documents().len();
    if count(old) <= 1 && count(new) <= 1 {
        return Some(document);
    }
    let title = |tree: &Tree, number| {
        let title = tree.document_title(number);
        (!title.name.is_empty()).then_some((title.kind, title.name))
    };
    let titles = |tree: &Tree| (0..count(tree)).map(|number| title(tree, number)).collect::<Vec<_>>();
    if let Some(wanted) = title(old, document) {
        return same_place(&titles(old), &titles(new), &Some(wanted));
    }
    let root = |tree: &Tree, number: usize| tree.documents().get(number).and_then(|document| document.root);
    let is_same = |one: usize, two: usize| match (root(old, one), root(new, two)) {
        (Some(one), Some(two)) => same_value(old, one, new, two).is_ok(),
        (one, two) => one.is_none() && two.is_none(),
    };
    by_content(count(old), count(new), document, is_same)
}

/// By its name, or by its content.
fn item_in_new(
    (old, old_items): (&Tree, &[NodeId]),
    (new, new_items): (&Tree, &[NodeId]),
    index: usize,
) -> Option<usize> {
    for key in ["name", "id", "key"] {
        let names =
            |tree: &Tree, items: &[NodeId]| items.iter().map(|item| name_of(tree, *item, key)).collect::<Vec<_>>();
        let names = (names(old, old_items), names(new, new_items));
        if let Some(name @ Some(_)) = names.0.get(index) {
            return same_place(&names.0, &names.1, name);
        }
    }
    let is_same = |one: usize, two: usize| match (old_items.get(one), new_items.get(two)) {
        (Some(one), Some(two)) => same_value(old, *one, new, *two).is_ok(),
        _ => false,
    };
    by_content(old_items.len(), new_items.len(), index, is_same)
}

fn name_of(tree: &Tree, item: NodeId, key: &str) -> Option<String> {
    let map = tree.resolve(item).ok()?;
    let mut entries = tree.entries(map).filter(|(found, _)| tree.value(*found) == key);
    let value = tree.resolve(entries.next()?.1).ok()?;
    (tree.node(value).kind == Kind::Scalar).then(|| tree.value(value).into_owned())
}

/// Where the only one with this name is now, if it was the only one before too.
fn same_place<Name: PartialEq>(old: &[Name], new: &[Name], name: &Name) -> Option<usize> {
    let is_single = old.iter().filter(|other| *other == name).count() == 1;
    let mut found = new.iter().enumerate().filter(|(_, other)| *other == name);
    let (place, _) = found.next().filter(|_| is_single)?;
    found.next().is_none().then_some(place)
}

/// The only one with the same content. If nothing else has moved, also the one at the same place.
fn by_content(old: usize, new: usize, wanted: usize, is_same: impl Fn(usize, usize) -> bool) -> Option<usize> {
    let has_stayed = old == new && (0..old).all(|number| number == wanted || is_same(number, number));
    if has_stayed {
        return Some(wanted);
    }
    let mut found = (0..new).filter(|number| is_same(wanted, *number));
    let place = found.next().filter(|_| found.next().is_none())?;
    let is_single = (0..old).filter(|number| is_same(*number, place)).count() == 1;
    is_single.then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    #[test]
    fn items_and_documents_are_found_by_what_they_are() {
        let two = "l:\n  - name: web\n    pull: Always\n  - name: db\n    pull: Always\n";
        let three = "l:\n  - name: proxy\n  - name: web\n    pull: Always\n  - name: db\n    pull: Always\n";
        let documents = "kind: A\nmetadata: {name: a}\nr: 1\n---\nkind: B\nmetadata: {name: b}\nr: 1\n";
        let moved = format!("x: 1\n---\n{documents}");
        for (old, new, document, path, expected) in [
            (two, three, 0, "l[1].pull", Some((0, "l[2].pull"))),
            (two, two, 0, "l[1].pull", Some((0, "l[1].pull"))),
            ("l: [a, b, c]\n", "l: [x, a, b, c]\n", 0, "l[1]", Some((0, "l[2]"))),
            // somebody else has changed this one, and nothing else
            ("l: [a, b, c]\n", "l: [a, x, c]\n", 0, "l[1]", Some((0, "l[1]"))),
            ("l: [a, b, c]\n", "l: [x, a, y, c]\n", 0, "l[1]", None),
            ("l: [a, a]\n", "l: [x, a, a]\n", 0, "l[1]", None),
            (two, "l:\n  - name: web\n", 0, "l[1].pull", None),
            (documents, &moved, 1, "r", Some((2, "r"))),
            (
                "a: 1\n---\na: 2\n",
                "x: 1\n---\na: 1\n---\na: 2\n",
                1,
                "a",
                Some((2, "a")),
            ),
            ("a: 1\n---\na: 2\n", "x: 1\n---\na: 1\n---\na: 3\n", 1, "a", None),
            ("a: 1\n", "b: 1\na: 1\n", 0, "a", Some((0, "a"))),
            ("l: [a]\n", "m: 1\n", 0, "l[0]", None),
        ] {
            let path: Path = path.parse().unwrap();
            let found = place_in_new(&parse(old), &parse(new), document, &path);
            let found = found.map(|(document, path)| (document, path.to_string()));
            assert_eq!(
                found,
                expected.map(|(document, path)| (document, path.to_string())),
                "{new}"
            );
        }
    }
}
