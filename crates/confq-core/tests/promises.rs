//! Split, combine and change difficult texts. The expected data is computed here, not by the library.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "the helpers of a test may stop at once"
)]

use confq_core::{
    Address, Editor, File, Kind, NodeId, Path, PutBackOptions, SplitBy, SplitOptions, Step, Tree, combine, parse,
};
use std::collections::{BTreeSet, HashMap};

/// Texts whose values change their meaning easily when they are moved.
const TEXTS: &[&str] = &[
    // document markers as values
    "a: ...\nb: ---\n",
    "- ...\n- --- # c\n- \"--- x\"\n",
    " ...\n",
    "a: x\n  ---\n  ...\n",
    "--- '...'\n--- \"---\"\n",
    // a byte order mark, percent signs and other marks inside values
    "a: '\u{FEFF}x' # c\nb: \"\u{FEFF}\"\n",
    "a: x\n  %YAML 1.2\nb: '%x'\n",
    "a: |\n  %TAG\n  ---\nb: 1\n",
    "a: x#y\nb: x:y\nc: -x\nd: ?x\ne: :x\n",
    // block text in all positions
    "a: |\n\n\n  x\nb: >+\n\nc: |-\n\n\nd: |+\n",
    "- |\n  x\n# c\n- >\n\n  y\n   z\n # d\n",
    "a:\n- |1\n  x\n- |2-\n   y\n",
    "a: |\n  x\n   \n \n\nb: 1\n",
    "a: |+\n  x\n ",
    "a: >\n  x\n  \ty\n\n  z",
    "a: |\n  # no comment\n # comment\nb: 1\n",
    "a:\n  |\n  x\nb:\n  # c\n  >-\n  y\n",
    "? |\n  x\n: |\n  y\n? >-\n  z\n",
    "a: !t |\n  x\nb: &b |2\n   y\nc: *b\n",
    "|\n  x\n  y\n",
    "|2\n   x\n",
    "# c\n|+\n x\n\n",
    "text: |+\n  first\n  second\n\n\n",
    "a: 1\ntext: |\n  first\n\n\n",
    // quoted text over several lines
    "a: 'x\n\n\n  y'\nb: \"x\\\n  \\ y\\\n\n  z\"\n",
    "a:\n  x\n  y\n\n  z # c\nb:\n    - x\n     y\n",
    "? \"a\n b\"\n: 1\n",
    "a: \"x\n\ty\"\n",
    // empty values, keys and lists
    "a:\nb:\n  -\n  - # c\n  -\n\n  -\nc: {}\nd: []\n",
    ": 1\n",
    "? \n: 1\n",
    "? a\n? b\n: c\n",
    "{a, b: , ? c, ? , \"d\": 1}\n",
    "[[], {}, [[]], a: , ? b]\n",
    "a: !!null\nb: &x\nc: *x\nd: !!str\n",
    "a: &a\nb: [*a, &b , *b]\n",
    "~: 1\nnull: 2\n",
    // comments in all positions
    "# a\n\n# b\n- # c\n  # d\n  a: 1 # e\n  # f\n # g\n# h\n\n# i\n- b\n\n# j\n",
    "a: # b\n\n  # c\n\n  d: 1\n\n\n  # e\nf: 1 # g\n  # h\n",
    "a: [ # b\n  1, # c\n  # d\n  2 # e\n  # f\n] # g\n",
    "{ # a\n  b: 1, # c\n  # d\n  e: # f\n    2 # g\n} # h\n",
    "? a # b\n# c\n: # d\n  e # f\n",
    "a: &x # b\n  c: 1\nd: !t # e\n  - 1\n",
    "a: #\n  b: 1 #\n#\n",
    "a: 1\n# b\n---\n# c\nd: 1\n# e\n...\n# f\n",
    // indentation
    "  a: 1\n  b:\n  - 1\n  -   c: 1\n      d: 2\n",
    "a:\n b:\n  c:\n   - - - 1\n     - 2\n",
    "-\n  -\n    - a\n-  -  b\n   -  c\n",
    "a:\n        b: 1\n        c:\n                d: 1\n",
    "a:  {b: 1,\nc: 2\n}\nd: [1,\n2]\n",
    "a:\tb\nc:\t{d: 1}\t# e\n",
    // anchors, aliases and tags
    "a: &a {b: &b [1, 2], c: *b}\nd: [*a, *b]\ne:\n  - *a\n  - <<: *a\n    f: *b\n",
    "a: &a |\n  x\nb: [*a]\nc: {d: *a}\n",
    "&a a: &b b\n*a : *b\n",
    "a: &x 1\nb: *x\nc: &x 2\nd: *x\n",
    "a: &a\n  - x # c\n  - &y y\nb: *a\nc: *y\n",
    "a: !<tag:e.com,2000:x> 1\nb: !x%21 2\nc: ! 3\nd: !!set {a, b}\n",
    "a: &a >-\n  x\n  y\n\n  z\nb:\n  c: *a\n\n  d: 1\n",
    "a: &a {on: Off, time: 12:30:00, q: \"no\"}\nb: {c: *a}\nc: [*a ]\n",
    "a: &a |+\n  x\n\nb: *a  \nc:\n  - *a # d\n  - *a \n",
    // line endings
    "a:\r\n  b: 'x\r\n\r\n    y'\r\n  # c\r\n\r\nd: |\r\n  z\r\n",
    "a: 1\rb:\r  - 2\r",
    "a: \"x\u{2028}  y\"\nb: |\n  x\u{85}  y\n",
    "a: 1\n\n\n\n",
    "a: 1\nb: 2",
];

const VALUES: &[&str] = &[
    "5",
    "...",
    "x, y",
    "a: 1\nb:\n  - 2 # c",
    "|\n  x\n\n  y\n",
    "|+\n  x\n\n",
    "- 1\n- 2",
    "&new {a: [1]}",
    "'---'",
    "x\n\n y",
    "# c\n'x'",
];

/// Follows all aliases. The result is only the same for the same data.
fn data(tree: &Tree, id: NodeId, depth: usize) -> String {
    let id = tree.resolve(id).unwrap();
    assert!(depth < 60, "an anchor contains itself");
    let children: Vec<_> = tree.children(id).map(|child| data(tree, child, depth + 1)).collect();
    let tag = tree.tag(id);
    match tree.node(id).kind {
        Kind::Map => format!("{tag}{{{}}}", children.join(",")),
        Kind::List => format!("{tag}[{}]", children.join(",")),
        _ if tag == "tag:yaml.org,2002:null" => "null".into(),
        _ => format!("{tag} {:?} {:?}", tree.value(id), tree.reading(id).form),
    }
}

fn documents(tree: &Tree) -> Vec<String> {
    tree.documents()
        .iter()
        .map(|document| data(tree, document.root.unwrap(), 0))
        .collect()
}

fn one(text: &str) -> String {
    let tree = parse(text);
    let tree = tree.valid().unwrap_or_else(|problem| panic!("{problem} in\n{text}"));
    documents(&tree).first().cloned().unwrap_or("null".into())
}

fn comments(text: &str) -> Vec<String> {
    let tree = parse(text);
    let mut found: Vec<_> = tree
        .comments()
        .map(|comment| tree.raw(comment.span).trim_end().to_string())
        .collect();
    found.sort();
    found
}

fn paths(tree: &Tree, number: usize) -> Vec<(Path, NodeId)> {
    let Some(root) = tree.documents().get(number).and_then(|document| document.root) else {
        return Vec::new();
    };
    let mut open = vec![(Path::default(), root)];
    let mut found = Vec::new();
    while let Some((path, id)) = open.pop() {
        for (index, item) in tree
            .children(id)
            .enumerate()
            .filter(|_| tree.node(id).kind == Kind::List)
        {
            open.push((path.join(Step::Index(index)), item));
        }
        let mut keys: HashMap<String, usize> = HashMap::new();
        tree.entries(id)
            .for_each(|(key, _)| *keys.entry(tree.value(key).into_owned()).or_default() += 1);
        for (key, value) in tree.entries(id) {
            let name = tree.value(key).into_owned();
            if tree.node(key).kind == Kind::Scalar && keys[&name] == 1 {
                open.push((path.join(Step::Key(name)), value));
            }
        }
        found.push((path, id));
    }
    found
}

fn files_of(tree: &Tree) -> Option<Vec<File>> {
    let plan = tree.plan_split(&SplitOptions::default()).ok()?;
    Some(
        plan.files()
            .iter()
            .map(|file| File::yaml(&file.name, &file.part.text))
            .collect(),
    )
}

#[test]
fn a_split_loses_nothing_and_the_circle_closes() {
    let mut split = 0;
    for text in TEXTS {
        let tree = parse(text)
            .valid()
            .unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
        let Some(files) = files_of(&tree) else { continue };
        split += 1;
        let plan = tree.plan_split(&SplitOptions::default()).unwrap();
        let mut all_comments = Vec::new();
        for file in plan.files() {
            let found = tree.find(file.part.document, &file.part.path).unwrap();
            assert_eq!(
                one(&file.part.text),
                data(&tree, found.value, 0),
                "{} of {text:?}",
                file.name
            );
            all_comments.extend(comments(&file.part.text));
        }
        all_comments.sort();
        assert_eq!(all_comments, comments(text), "{text:?}");
        let back = tree.put_back(&files, &PutBackOptions::default()).unwrap();
        assert_eq!((back.changed.text.as_str(), back.parts.len()), (*text, 0));
    }
    assert!(split > 50, "only {split} texts were split");
}

#[test]
fn combined_texts_come_back() {
    for text in TEXTS {
        let files = [File::yaml("a.yml", *text), File::yaml("b.yml", *text)];
        let combined = combine(&files).unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
        let tree = parse(&combined.text).valid().unwrap();
        let options = SplitOptions {
            by: SplitBy::Key,
            ..SplitOptions::default()
        };
        for file in tree.plan_split(&options).unwrap().files() {
            if file.mark.is_some() {
                assert_eq!(file.part.text, *text);
                continue;
            }
            assert_eq!(one(&file.part.text), one(text), "{text:?}");
            assert_eq!(comments(&file.part.text), comments(text), "{text:?}");
        }
    }
}

/// Applies the change to the old data and compares that with the new text.
fn check_change(text: &str, number: usize, path: &Path, value: &str, after: &str) {
    let (before, after_tree) = (parse(text), parse(after).valid().unwrap());
    let (old, new) = (documents(&before), documents(&after_tree));
    assert_eq!(old.len(), new.len());
    for index in 0..old.len() {
        assert!(
            index == number || old[index] == new[index],
            "another document changed in {after}"
        );
    }
    let found = after_tree.find(number, path).unwrap();
    assert_eq!(
        data(&after_tree, found.value, 0),
        one(value),
        "{path} of {text:?} became {after:?}"
    );
    let has_aliases = text.contains('*');
    for (other, id) in paths(&before, number) {
        let is_related = other.steps().starts_with(path.steps()) || path.steps().starts_with(other.steps());
        if is_related || has_aliases {
            continue;
        }
        let found = after_tree
            .find(number, &other)
            .unwrap_or_else(|problem| panic!("{problem} in {after:?}"));
        assert_eq!(
            data(&after_tree, found.value, 0),
            data(&before, id, 0),
            "{other} changed in {after:?}"
        );
    }
}

#[test]
fn a_new_value_changes_only_its_place() {
    let (mut changed, mut refused) = (0, 0);
    for text in TEXTS {
        let tree = parse(text).valid().unwrap();
        for number in 0..tree.documents().len() {
            for (path, _) in paths(&tree, number) {
                for value in VALUES {
                    let mut editor = Editor::new(&tree).unwrap();
                    let options = confq_core::SetOptions {
                        read_as: confq_core::ReadAs::Yaml,
                        creates_path: false,
                    };
                    match editor
                        .set(number, &path, value, options)
                        .and_then(|editor| editor.clone().finish())
                    {
                        Ok(result) => {
                            changed += 1;
                            check_change(text, number, &path, value, &result.text);
                        }
                        Err(problem) => {
                            // ... ends a document, any other refusal needs a reason
                            let is_justified = match problem.code {
                                "empty-value" => *value == "...",
                                "comment-in-brackets" => value.contains('#'),
                                "lost-anchor" => text.contains('&'),
                                "merge-without-map" => text.contains("<<"),
                                _ => false,
                            };
                            assert!(is_justified, "{text:?} {path} {value:?}: {problem:?}");
                            refused += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(
        changed > 2500 && refused < 400,
        "{changed} changes were made and {refused} refused"
    );
}

#[test]
fn a_path_with_a_star_finds_what_is_there_and_nothing_else() {
    let (mut entries, mut keys) = (0, 0);
    // an alias as a key has no name to ask for, and merge keys bring entries of other maps
    for text in TEXTS
        .iter()
        .filter(|text| !text.contains("<<") && !text.contains("*a :"))
    {
        let tree = parse(text).valid().unwrap();
        for number in 0..tree.documents().len() {
            let known: Vec<Vec<Step>> = paths(&tree, number)
                .iter()
                .map(|(path, _)| path.steps().to_vec())
                .collect();
            let find = |typed: &str| -> Vec<Vec<Step>> {
                let address: Address = typed.parse().unwrap();
                let found = tree
                    .matches(number, &address)
                    .unwrap_or_else(|problem| panic!("{problem} for {typed} in {text:?}"));
                found.iter().map(|place| place.path.steps().to_vec()).collect()
            };
            let as_set = |steps: Vec<Vec<Step>>| steps.into_iter().collect::<BTreeSet<_>>();

            for (path, id) in paths(&tree, number) {
                if !matches!(tree.node(id).kind, Kind::Map | Kind::List) {
                    continue;
                }
                let found = find(&format!("{path}[*]"));
                let is_below =
                    |steps: &&Vec<Step>| steps.len() == path.steps().len() + 1 && steps.starts_with(path.steps());
                let expected: Vec<_> = known.iter().filter(is_below).cloned().collect();
                entries += found.len();
                assert_eq!(as_set(found), as_set(expected), "{path}[*] in {text:?}");
            }

            let names: BTreeSet<&str> = known
                .iter()
                .filter_map(|steps| match steps.last() {
                    Some(Step::Key(name)) => Some(name.as_str()),
                    _ => None,
                })
                .collect();
            for name in names {
                let step = Path::default().join(Step::Key(name.into()));
                let found = find(&format!("[**].{step}"));
                let has_name = |steps: &&Vec<Step>| steps.last() == Some(&Step::Key(name.into()));
                let expected: Vec<_> = known.iter().filter(has_name).cloned().collect();
                keys += found.len();
                assert_eq!(as_set(found), as_set(expected), "[**].{step} in {text:?}");
            }
        }
    }
    assert!(
        entries > 150 && keys > 100,
        "only {entries} entries and {keys} keys were found"
    );
}

#[test]
fn a_new_value_that_is_set_twice_changes_nothing_the_second_time() {
    let values = [
        "5 # c",
        "- 80 # web",
        "a: 1 # x\nb: 2",
        "# u\n- 80 # web\n- 90 # tls\n# v",
        "# u\na: 1\n",
        "# u\n5 # c",
        "5\n# v",
        "[1, # x\n  2] # y",
        "| # x\n  y\n",
        "a: 1 # x\nb: | # y\n  z\n# v",
        "!t # x\n- 1",
        "&new # x\na: 1 # y",
    ];
    let mut count = 0;
    for text in TEXTS {
        let tree = parse(text).valid().unwrap();
        for number in 0..tree.documents().len() {
            for (path, _) in paths(&tree, number) {
                for value in VALUES.iter().chain(&values) {
                    let options = confq_core::SetOptions {
                        read_as: confq_core::ReadAs::Yaml,
                        creates_path: false,
                    };
                    let set = |text: &str| {
                        let tree = parse(text).valid().unwrap();
                        let mut editor = Editor::new(&tree).unwrap();
                        editor.set(number, &path, value, options).ok()?;
                        Some(editor.text().to_string())
                    };
                    let Some(once) = set(text) else { continue };
                    count += 1;
                    let twice = set(&once).unwrap();
                    // a tab before a comment may become a space
                    let [once, twice] = [once, twice].map(|text| text.replace("\t#", " #"));
                    assert_eq!(twice, once, "{text:?} {path} {value:?}");
                }
            }
        }
    }
    assert!(count > 5000, "only {count} values were set");
}

#[test]
fn new_and_deleted_entries_change_only_their_place() {
    let (mut added, mut deleted) = (0, 0);
    for text in TEXTS {
        let tree = parse(text).valid().unwrap();
        for number in 0..tree.documents().len() {
            for (path, id) in paths(&tree, number) {
                let step = match tree.node(id).kind {
                    Kind::Map => Some(Step::Key("confq new".into())),
                    Kind::List => Some(Step::NewItem),
                    _ => None,
                };
                for value in VALUES.iter().filter(|_| step.is_some()) {
                    let mut editor = Editor::new(&tree).unwrap();
                    let step = step.clone().unwrap();
                    let new = path.join(step.clone());
                    let options = confq_core::SetOptions {
                        read_as: confq_core::ReadAs::Yaml,
                        creates_path: false,
                    };
                    let Ok(_) = editor.set(number, &new, value, options) else {
                        continue;
                    };
                    added += 1;
                    let at = match step {
                        Step::NewItem => path.join(Step::Index(tree.children(id).count())),
                        _ => new,
                    };
                    check_change(text, number, &at, value, editor.text());
                }
                if path.is_empty() {
                    continue;
                }
                let mut editor = Editor::new(&tree).unwrap();
                if editor.delete(number, &path).is_err() {
                    continue;
                }
                deleted += 1;
                let after = parse(editor.text()).valid().unwrap();
                let (around, last) = path.split_last().unwrap();
                let left = after.find(number, &around).unwrap();
                let count = tree.children(tree.find(number, &around).unwrap().value).count();
                let step = if matches!(last, Step::Key(_)) { 2 } else { 1 };
                assert_eq!(after.children(left.value).count(), count - step, "{path} of {text:?}");
            }
        }
    }
    assert!(
        added > 500 && deleted > 100,
        "{added} entries were added and {deleted} deleted"
    );
}

#[test]
fn a_changed_part_changes_only_its_place() {
    let (mut changed, mut refused) = (0, 0);
    for text in TEXTS {
        let tree = parse(text).valid().unwrap();
        let Some(files) = files_of(&tree) else { continue };
        let plan = tree.plan_split(&SplitOptions::default()).unwrap();
        for (index, file) in plan.files().iter().enumerate() {
            let part = parse(&file.part.text).valid().unwrap();
            for (path, _) in paths(&part, 0) {
                for value in VALUES {
                    let mut editor = Editor::new(&part).unwrap();
                    let options = confq_core::SetOptions {
                        read_as: confq_core::ReadAs::Yaml,
                        creates_path: false,
                    };
                    if editor.set(0, &path, value, options).is_err() {
                        continue;
                    }
                    let mut files = files.clone();
                    files[index].text = editor.text().to_string();
                    let Ok(back) = tree.put_back(&files, &PutBackOptions::default()) else {
                        refused += 1;
                        continue;
                    };
                    changed += 1;
                    let after = parse(&back.changed.text).valid().unwrap();
                    let found = after.find(file.part.document, &file.part.path).unwrap();
                    assert_eq!(
                        data(&after, found.value, 0),
                        one(&files[index].text),
                        "{text:?} {path} {value:?}"
                    );
                    if back
                        .changed
                        .notes
                        .iter()
                        .any(|note| note.message.contains("still has an old value"))
                    {
                        continue;
                    }
                    for (other, planned) in plan.files().iter().enumerate().filter(|(other, _)| *other != index) {
                        let found = after.find(planned.part.document, &planned.part.path).unwrap();
                        let wanted = one(&files[other].text);
                        assert_eq!(
                            data(&after, found.value, 0),
                            wanted,
                            "{} in {:?}",
                            planned.name,
                            back.changed.text
                        );
                    }
                    let again = after.put_back(&files, &PutBackOptions::default()).unwrap();
                    assert_eq!(
                        again.changed.text, back.changed.text,
                        "a second time, {text:?} {path} {value:?}"
                    );
                }
            }
        }
    }
    assert!(
        changed > 1000 && refused * 10 < changed,
        "{changed} parts went back and {refused} were refused"
    );
}
