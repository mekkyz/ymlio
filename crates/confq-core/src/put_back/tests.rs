use super::*;
use crate::{is_yaml_name, parse};

const SITE: &str = "# file\nname: demo\n\nservices: # all\n  # the page\n  web:\n    image:   nginx:1.25   # pinned\n    ports: [\"80:80\", 443]\n\n  db:\n      image: postgres\n      # - below\n\n# end\nvolumes:\n  data:\n";

/// A file with the content `gone` is missing.
fn back(text: &str, options: &PutBackOptions, changes: &[(&str, &str)]) -> Result<PutBack> {
    let tree = parse(text).valid()?;
    let plan = tree.plan_split(&options.split)?;
    let mut files: Vec<File> = plan
        .files()
        .iter()
        .map(|file| File {
            is_text: file.mark.is_some(),
            ..File::yaml(&file.name, &file.part.text)
        })
        .collect();
    for (name, content) in changes {
        files
            .iter_mut()
            .filter(|file| file.name == *name)
            .for_each(|file| file.text = content.to_string());
        if !files.iter().any(|file| file.name == *name) {
            files.push(File {
                is_text: !is_yaml_name(name),
                ..File::yaml(*name, *content)
            });
        }
    }
    files.retain(|file| file.text != "gone");
    tree.put_back(&files, options)
}

fn report(back: &PutBack) -> String {
    let parts = back
        .parts
        .iter()
        .map(|part| format!("{:?} {}", part.action, part.name).to_lowercase());
    let notes = back.changed.notes.iter().map(|note| format!("note: {}", note.message));
    parts.chain(notes).collect::<Vec<_>>().join("|")
}

#[test]
fn nothing_is_left_of_the_first_document() {
    let options = PutBackOptions {
        split: SplitOptions {
            by: SplitBy::Document,
            ..Default::default()
        },
        deletes_missing: true,
        ..Default::default()
    };
    for (text, expected) in [
        ("a: 1\n---\nb: 1\n", "b: 1\n"),
        ("a: 1\n...\n---\nb: 1\n", "---\nb: 1\n"),
        ("a: 1\n... # one\n---\nb: 1\n", "---\nb: 1\n"),
        // libyaml refuses a text that starts with ...
        ("a: 1\n...\n...\n---\nb: 1\n", "---\nb: 1\n"),
        ("a: 1\n...\n# one\n...\n# two\nb: 1\n", "# two\nb: 1\n"),
    ] {
        let found = back(text, &options, &[("document-1.yml", "gone")]).unwrap();
        assert_eq!(found.changed.text, expected, "{text:?}");
    }
}

#[test]
fn the_three_dots_above_a_percent_sign_stay_without_their_document() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    let end = "%YAML 1.2\n---\nc: 1\n";
    let last = back("a: 1\n...\n---\nb: 1\n", &options, &[("document-2.yml", "gone")]).unwrap();
    assert_eq!(last.changed.text, "a: 1\n...\n");
    for (text, expected) in [
        ("a: 1\n---\nb: 1\n...\n", "a: 1\n...\n"),
        ("a: 1\n--- # b\nb: 1\n... # c\n# d\n", "a: 1\n... # c\n# d\n"),
        ("a: 1\n...\n---\nb: 1\n...\n", "a: 1\n...\n"),
        ("a: 1\n...\n%YAML 1.2\n---\nb: 1\n...\n", "a: 1\n...\n"),
    ] {
        let found = back(&format!("{text}{end}"), &options, &[("document-2.yml", "gone")]).unwrap();
        assert_eq!(found.changed.text, format!("{expected}{end}"), "{text:?}");
    }
}

#[test]
fn a_document_with_its_own_three_dots_needs_nothing_of_a_deleted_one() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    let gone = ("document-2.yml", "gone");
    let (head, end) = ("%YAML 1.2\n---\n", "%YAML 1.2\n---\nc: 3\n");
    let second = "---\nb: 2\n... # b\n# about b\n...\n";
    let dots = "... # b\n# about b\n...\n";
    for (text, first, expected) in [
        (
            format!("{head}a: 1\n{second}{end}"),
            format!("{head}a: 5\n...\n"),
            format!("{head}a: 5\n...\n{end}"),
        ),
        (
            format!("{head}a: 1\n{second}"),
            format!("{head}a: 5\n...\n"),
            format!("{head}a: 5\n"),
        ),
        // otherwise the line of the second one stays
        (
            format!("{head}a: 1\n{second}{end}"),
            format!("{head}a: 5\n"),
            format!("{head}a: 5\n{dots}{end}"),
        ),
        (
            format!("a: 1\n{second}{end}"),
            "a: 5\n...\n".into(),
            format!("a: 5\n{dots}{end}"),
        ),
    ] {
        let found = back(&text, &options, &[("document-1.yml", &first), gone]).unwrap();
        assert_eq!(found.changed.text, expected, "{first:?} in {text:?}");
        let note = "note: this comment goes too, because it was in document-2.yml: # about b";
        let is_gone = !expected.contains("# about b");
        assert_eq!(report(&found).contains(note), is_gone, "{first:?} in {text:?}");
    }
}

#[test]
fn a_new_part_can_come_with_a_removal() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    let gone = ("document-1.yml", "gone");
    let text = "a: 1\n---\nb: 1\n...\n%YAML 1.2\n---\n";
    let found = back(text, &options, &[gone, ("document-3.yml", "c: 1\n")]).unwrap();
    assert_eq!(found.changed.text, "b: 1\n...\n---\nc: 1\n");
    let found = back(
        "a: 1\n---\nb: 1\n---\nc: 1\n",
        &options,
        &[gone, ("document-4.yml", "")],
    )
    .unwrap();
    assert_eq!(found.changed.text, "b: 1\n---\nc: 1\n---\n");
}

#[test]
fn a_document_between_others_goes_without_a_change_to_them() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    for (text, expected) in [
        ("a: |+\n  x\n\n---\nb: 1\n...\n---\nc: 1\n", "a: |+\n  x\n\n---\nc: 1\n"),
        ("a: 1\n---\nb: 1\n...\nc: 1\n", "a: 1\n...\nc: 1\n"),
        // a script can count on this empty line
        ("a: 1\n---\nb: 1\n...\n---\nc: 1\n", "a: 1\n\n---\nc: 1\n"),
        ("a: 1\n---\nb: 1\n---\nc: 1\n", "a: 1\n---\nc: 1\n"),
    ] {
        let found = back(text, &options, &[("document-2.yml", "gone")]).unwrap();
        assert_eq!(found.changed.text, expected, "{text:?}");
    }
}

#[test]
fn comments_that_go_with_a_document_are_named() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    for (text, gone, expected) in [
        (
            "# top\n\n# web\na: 1\n---\nb: 1\n",
            1,
            Some((1, "document-1.yml: # top")),
        ),
        ("# top\na: 1\n---\nb: 1\n", 1, Some((1, "document-1.yml: # top"))),
        (
            "a: 1\n---\n# x\n\n# db\nb: 1 # y\n# z\n",
            2,
            Some((3, "document-2.yml: # x and 1 more line")),
        ),
        ("a: 1\n---\n# x\n---\nb: 1\n", 2, Some((3, "document-2.yml: # x"))),
        ("# top\n\na: 1\n---\n# db\nb: 1 # y\n", 2, None),
        ("a: 1\n---\nb: 1\n... # x\n# c\n---\nc: 1\n", 2, None),
    ] {
        let name = format!("document-{gone}.yml");
        let found = back(text, &options, &[(&name, "gone")]).unwrap();
        let notes = found.changed.notes.iter().filter_map(|note| {
            let (_, comment) = note.message.split_once("because it was in ")?;
            Some((note.place?.line, comment))
        });
        assert_eq!(notes.collect::<Vec<_>>(), Vec::from_iter(expected), "{text:?}");
    }
}

#[test]
fn a_comment_of_the_next_document_is_kept() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    let text = "a: 1\n---\nb: 1\n...\n# c\n---\nc: 1\n";
    let second = ("document-2.yml", "gone");
    let found = back(text, &options, &[second]).unwrap();
    assert_eq!(found.changed.text, "a: 1\n...\n# c\n---\nc: 1\n");
    let found = back(text, &options, &[("document-1.yml", "gone"), second]).unwrap();
    assert_eq!(found.changed.text, "# c\n---\nc: 1\n");
}

#[test]
fn changed_parts_go_back_to_their_place() {
    let services: Path = "services".parse().unwrap();
    let volumes: Path = "volumes".parse().unwrap();
    let at = |at| PutBackOptions {
        split: SplitOptions {
            at: Some(at),
            ..SplitOptions::default()
        },
        ..Default::default()
    };
    let (services, volumes, whole) = (at(&services), at(&volumes), PutBackOptions::default());
    let folders = ["logs".to_string()];
    let with_folder = PutBackOptions {
        folders: &folders,
        ..whole
    };
    let pattern = PutBackOptions {
        split: SplitOptions {
            name_pattern: Some("x-{key}.yml"),
            ..Default::default()
        },
        ..whole
    };
    let follows = "still has an old value, because an alias in the text follows the change of another part, split again to renew it";
    for (name, text, options, changes, expected, expected_report) in [
        (
            "one value",
            SITE,
            services,
            vec![(
                "web.yml",
                "# all\n# the page\nimage:   nginx:1.29   # pinned\nports: [\"80:80\", 443]\n",
            )],
            SITE.replace("1.25", "1.29"),
            "replaced web.yml".to_string(),
        ),
        (
            "dots below a comment",
            "# c\na: ...\nb: --- x\n",
            whole,
            vec![("a.yml", "# d\n ...\n"), ("b.yml", " --- y\n")],
            "# d\na: ...\nb: --- y\n".to_string(),
            "replaced a.yml|replaced b.yml".to_string(),
        ),
        (
            "three dots stay",
            "a: 1\n...\n\n# end\n",
            whole,
            vec![("a.yml", "2\n# end\n")],
            "a: 2\n...\n\n# end\n".to_string(),
            "replaced a.yml".to_string(),
        ),
        (
            "a comment behind three dots changes",
            "a:\n  b: 1\n... # one\n# two\n",
            whole,
            vec![("a.yml", "b: 2\n# new\n# two\n")],
            "a:\n  b: 2\n... # new\n# two\n".to_string(),
            "replaced a.yml".to_string(),
        ),
        (
            "aliases outside of the parts",
            "services:\n  web: &w\n    p: 1\n    q: &q 1\n  db: {p: 2}\ncopy: *w\nsame: *q\n",
            services,
            vec![("web.yml", "&w\np: 9\nq: &q 1\n")],
            "services:\n  web: &w\n    p: 9\n    q: &q 1\n  db: {p: 2}\ncopy: *w\nsame: *q\n".to_string(),
            "replaced web.yml|note: the alias *w gets the new value too".to_string(),
        ),
        (
            "one line more",
            SITE,
            services,
            vec![(
                "web.yml",
                "# all\n# the page\nimage:   nginx:1.25   # pinned\nuser: 5\nports: [\"80:80\", 443]\n",
            )],
            SITE.replace("pinned\n", "pinned\n    user: 5\n"),
            "replaced web.yml".into(),
        ),
        (
            "one line less",
            SITE,
            services,
            vec![("web.yml", "# all\n# the page\nimage:   nginx:1.25   # pinned\n")],
            SITE.replace("    ports: [\"80:80\", 443]\n", ""),
            "replaced web.yml".into(),
        ),
        (
            "one line more at the end",
            SITE,
            services,
            vec![("db.yml", "image: postgres\n# - below\nuser: 5\n")],
            SITE.replace("# - below\n", "# - below\n      user: 5\n"),
            "replaced db.yml".into(),
        ),
        (
            "comment above the key and value below it",
            SITE,
            services,
            vec![(
                "web.yml",
                "# all\n# the site\nimage:   apache   # pinned\nports: [\"80:80\", 443]\n",
            )],
            SITE.replace("the page", "the site").replace("nginx:1.25", "apache"),
            "replaced web.yml".into(),
        ),
        (
            "second comment above the key",
            SITE,
            services,
            vec![(
                "web.yml",
                "# all\n# the page\n# of the shop\nimage:   nginx:1.25   # pinned\nports: [\"80:80\", 443]\n",
            )],
            SITE.replace("# the page\n", "# the page\n  # of the shop\n"),
            "replaced web.yml".into(),
        ),
        (
            "new comment above a map",
            SITE,
            services,
            vec![("db.yml", "# data\nimage: postgres\n# - below\n")],
            SITE.replace("  db:\n", "  db:\n      # data\n"),
            "replaced db.yml".into(),
        ),
        (
            "value in place of a map",
            SITE,
            services,
            vec![("db.yml", "none\n")],
            SITE.replace("db:\n      image: postgres\n      # - below\n", "db: none\n"),
            "replaced db.yml".into(),
        ),
        (
            "nothing in place of a map",
            SITE,
            services,
            vec![("db.yml", "")],
            SITE.replace("db:\n      image: postgres\n      # - below\n", "db:\n"),
            "replaced db.yml".into(),
        ),
        (
            "map in place of nothing",
            SITE,
            volumes,
            vec![("data.yml", "driver: local\n")],
            SITE.replace("  data:\n", "  data:\n    driver: local\n"),
            "replaced data.yml".into(),
        ),
        (
            "two parts",
            SITE,
            whole,
            vec![("name.yml", "# file\ntest\n"), ("volumes.yml", "# end\ndata:\nmore:\n")],
            SITE.replace("demo", "test") + "  more:\n",
            "replaced name.yml|replaced volumes.yml".into(),
        ),
        (
            "comment above a single value",
            "a: 1\nb: 2\n",
            whole,
            vec![("b.yml", "# two\n2\n")],
            "a: 1\n# two\nb: 2\n".into(),
            "replaced b.yml".into(),
        ),
        (
            "comment below a single value",
            "a: 1\nb: 2\n",
            whole,
            vec![("a.yml", "1\n# one\n")],
            "a: 1\n  # one\nb: 2\n".into(),
            "replaced a.yml".into(),
        ),
        (
            "blank lines at the ends of a file do not count",
            SITE,
            services,
            vec![("db.yml", "\n\nimage: postgres\n# - below\n\n\n")],
            SITE.into(),
            String::new(),
        ),
        (
            "line breaks of another system do not count",
            SITE,
            services,
            vec![("db.yml", "image: postgres\r\n# - below\r\n")],
            SITE.into(),
            String::new(),
        ),
        (
            "missing line break at the end does not count",
            SITE,
            services,
            vec![("db.yml", "image: postgres\n# - below")],
            SITE.into(),
            String::new(),
        ),
        (
            "mark of a document does not count",
            SITE,
            services,
            vec![("db.yml", "\u{FEFF}---\nimage: postgres\n# - below\n...\n")],
            SITE.into(),
            String::new(),
        ),
        (
            "file with windows line endings",
            "a:\r\n  b: 1\r\n  c: 2\r\n",
            whole,
            vec![("a.yml", "b: 1\nc: 3\n")],
            "a:\r\n  b: 1\r\n  c: 3\r\n".into(),
            "replaced a.yml".into(),
        ),
        (
            "no line break at the end",
            "a: 1\nb:\n  c: 2",
            whole,
            vec![("b.yml", "c: 3\nd: 4\n")],
            "a: 1\nb:\n  c: 3\n  d: 4".into(),
            "replaced b.yml".into(),
        ),
        (
            "lines without a break at the end",
            "a: 1\nb: |\n  x",
            whole,
            vec![("b.yml", "|\n  y\n")],
            "a: 1\nb: |\n  y\n".into(),
            "replaced b.yml".into(),
        ),
        (
            "open end that does not count",
            "a: 1\nb:\n  c: 2\n  d: >-\n    x",
            whole,
            vec![("b.yml", "c: 3\nd: >-\n  x\n")],
            "a: 1\nb:\n  c: 3\n  d: >-\n    x".into(),
            "replaced b.yml".into(),
        ),
        (
            "part that is indented as a whole",
            "a:\n  b: 1\nc: 2\n",
            whole,
            vec![("a.yml", "   b: 1\n   # new\n   d: 3\n"), ("c.yml", "  3\n")],
            "a:\n  b: 1\n  # new\n  d: 3\nc: 3\n".into(),
            "replaced a.yml|replaced c.yml".into(),
        ),
        (
            "odd indentation",
            "a:\n  b: 'x\n y\n   z'\n  c: [1,\n 2]\nd: 1\n",
            whole,
            vec![("a.yml", "b: 'x\ny\n z'\nc: [1,\n3]\n")],
            "a:\n  b: 'x\n y\n   z'\n  c: [1,\n 3]\nd: 1\n".into(),
            "replaced a.yml".into(),
        ),
        (
            "inside braces",
            "{\"a\": 1, \"b\": {\"c\": 2}}\n",
            whole,
            vec![("b.yml", "{\"c\": 3}\n")],
            "{\"a\": 1, \"b\": {\"c\": 3}}\n".into(),
            "replaced b.yml".into(),
        ),
        (
            "map over lines inside braces",
            "{a: 1, b: 2} # c\n",
            whole,
            vec![("a.yml", "x: 1\ny: 2\n")],
            "{a: {x: 1, y: 2}, b: 2} # c\n".into(),
            "replaced a.yml".into(),
        ),
        (
            "list",
            "- a: 1\n  b: 2\n- c # c\n",
            whole,
            vec![("item-1.yml", "a: 1\nb: 3\n"), ("item-2.yml", "# c\nd\n")],
            "- a: 1\n  b: 3\n# c\n- d\n".into(),
            "replaced item-1.yml|replaced item-2.yml".into(),
        ),
        (
            "document",
            "# one\na: 1\n---\nb:   2 # two\nc: 3\n",
            whole,
            vec![("document-2.yml", "b:   2 # two\nc: 4\n")],
            "# one\na: 1\n---\nb:   2 # two\nc: 4\n".into(),
            "replaced document-2.yml".into(),
        ),
        (
            "document on the line of its mark",
            "--- 1\n--- 2\n",
            whole,
            vec![("document-2.yml", "3\n")],
            "--- 1\n--- 3\n".into(),
            "replaced document-2.yml".into(),
        ),
        (
            "text",
            "a.txt:\n  __RAW: |\n    one\n    two\nb: 1\n",
            whole,
            vec![("a.txt", "one\nTWO\nthree\n")],
            "a.txt:\n  __RAW: |\n    one\n    TWO\n    three\nb: 1\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "text with another indentation",
            "a.txt:\n  __RAW: |-\n        one\n        two\nb: 1\n",
            whole,
            vec![("a.txt", "one\nzwei")],
            "a.txt:\n  __RAW: |-\n        one\n        zwei\nb: 1\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "text that ends in another way",
            "a.txt:\n  __RAW: |\n    one\nb: 1\n",
            whole,
            vec![("a.txt", "one")],
            "a.txt:\n  __RAW: one\nb: 1\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "a value for a key with only a comment",
            "a: # c\nb: # d\n",
            whole,
            vec![("a.yml", "5\n"), ("b.yml", "# d\nx: 1\n")],
            "a: 5\nb:\n  # d\n  x: 1\n".into(),
            "replaced a.yml|replaced b.yml".into(),
        ),
        (
            "text inside braces",
            "a.txt: {__RAW: 'x'}\n",
            whole,
            vec![("a.txt", "on\n")],
            "a.txt: {__RAW: \"on\\n\"}\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "text with a character that needs an escape",
            "a.txt: {__RAW: 'x'}\n",
            whole,
            vec![("a.txt", "a\u{7f}b")],
            "a.txt: {__RAW: \"a\\x7Fb\"}\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "text in windows line endings",
            "a.txt:\r\n  __RAW: |\r\n    one\r\n",
            whole,
            vec![("a.txt", "two\nthree\n")],
            "a.txt:\r\n  __RAW: |\r\n    two\r\n    three\r\n".into(),
            "replaced a.txt".into(),
        ),
        (
            "new part",
            SITE,
            services,
            vec![("cache.yml", "image: redis\n")],
            SITE.replace("# - below\n", "# - below\n\n  cache:\n    image: redis\n"),
            "added cache.yml".into(),
        ),
        (
            "new part at the end",
            "a:\n  x: 1\nb: 2 # two\n",
            whole,
            vec![("c.yml", "# three\ny:\n- 3\n")],
            "a:\n  x: 1\nb: 2 # two\nc:\n  # three\n  y:\n  - 3\n".into(),
            "added c.yml".into(),
        ),
        (
            "new part below a comment",
            "a: 1\n# - below\n",
            whole,
            vec![("b.yml", "2\n")],
            "a: 1\n# - below\n\nb: 2\n".into(),
            "added b.yml".into(),
        ),
        (
            "new part below a comment that belongs to the last one",
            "services:\n  web: 1\n  db:\n    image: x\n",
            services,
            vec![("db.yml", "image: x\n\n# only at night\n"), ("cache.yml", "image: y\n")],
            "services:\n  web: 1\n  db:\n    image: x\n\n    # only at night\n  cache:\n    image: y\n".into(),
            "replaced db.yml|added cache.yml".into(),
        ),
        (
            "new part between file names",
            "a.yml: 1\nb.yml: 2\n",
            whole,
            vec![("c.yml", "3\n")],
            "a.yml: 1\nb.yml: 2\nc.yml: 3\n".into(),
            "added c.yml".into(),
        ),
        (
            "new text between texts",
            "a.txt: {__RAW: x}\n",
            whole,
            vec![("b.txt", "y\n")],
            "a.txt: {__RAW: x}\nb.txt:\n  __RAW: |\n    y\n".into(),
            "added b.txt".into(),
        ),
        (
            "text that is no part",
            "a: 1\n",
            whole,
            vec![("README.md", "y\n")],
            "a: 1\n".into(),
            String::new(),
        ),
        (
            "new part in a folder",
            "conf/:\n  a: 1\nlogs/:\nb: 1\n",
            with_folder,
            vec![("conf/c.yml", "2\n"), ("logs/d.yml", "3\n"), ("x/e.yml", "4\n")],
            "conf/:\n  a: 1\n  c: 2\nlogs/:\n  d: 3\nb: 1\nx/e: 4\n".into(),
            "added conf/c.yml|added logs/d.yml|added x/e.yml".into(),
        ),
        (
            "new part in an empty map",
            "services: {}\nb: 1\n",
            services,
            vec![("web.yml", "image: nginx\n")],
            "services:\n  web:\n    image: nginx\nb: 1\n".into(),
            "added web.yml".into(),
        ),
        (
            "new route",
            "/a: 1\n/a/{id}: 2\n",
            whole,
            vec![("b/{id}.yml", "3\n")],
            "/a: 1\n/a/{id}: 2\n/b/{id}: 3\n".into(),
            "added b/{id}.yml".into(),
        ),
        (
            "new part with a pattern",
            "a: 1\n",
            pattern,
            vec![("x-b.yml", "2\n")],
            "a: 1\nb: 2\n".into(),
            "added x-b.yml".into(),
        ),
        (
            "new items in their order",
            "- 1\n",
            whole,
            vec![
                ("item-10.yml", "10\n"),
                ("item-2.yml", "2\n"),
                ("item-3.yml", "3\n"),
                ("item-4.yml", "4\n"),
                ("item-5.yml", "5\n"),
                ("item-6.yml", "6\n"),
                ("item-7.yml", "7\n"),
                ("item-8.yml", "8\n"),
                ("item-9.yml", "9\n"),
            ],
            "- 1\n- 2\n- 3\n- 4\n- 5\n- 6\n- 7\n- 8\n- 9\n- 10\n".into(),
            (2..=10)
                .map(|number| format!("added item-{number}.yml"))
                .collect::<Vec<_>>()
                .join("|"),
        ),
        (
            "new document",
            "a: 1\n---\nb: |\n  x",
            whole,
            vec![("document-3.yml", "# c\nc: 1\n")],
            "a: 1\n---\nb: |-\n  x\n---\n# c\nc: 1\n".into(),
            "added document-3.yml".into(),
        ),
        (
            "new document in place of an empty one",
            "a: 1\n---\nb: 1\n---\n",
            whole,
            vec![("document-3.yml", "c: 1\n")],
            "a: 1\n---\nb: 1\n---\nc: 1\n".into(),
            "added document-3.yml".into(),
        ),
        (
            "part with another name now",
            "apiVersion: v1\nkind: Pod\nmetadata: {name: a}\n---\napiVersion: v1\nkind: Pod\nmetadata: {name: b}\n",
            whole,
            vec![("pod-a.yml", "apiVersion: v1\nkind: Pod\nmetadata: {name: c}\n")],
            "apiVersion: v1\nkind: Pod\nmetadata: {name: c}\n---\napiVersion: v1\nkind: Pod\nmetadata: {name: b}\n"
                .into(),
            "replaced pod-a.yml|note: pod-a.yml would get the name pod-c.yml from a split now, rename it".into(),
        ),
        (
            "alias that follows",
            "a: &x\n  k: 1\nb: *x\n",
            whole,
            vec![("a.yml", "&x\nk: 2\n")],
            "a: &x\n  k: 2\nb: *x\n".into(),
            format!("replaced a.yml|note: b.yml {follows}"),
        ),
        (
            "alias that follows in a changed part",
            "a: &x\n  k: 1\nb:\n  m: *x\n  l: 2\n",
            whole,
            vec![("a.yml", "&x\nk: 2\n"), ("b.yml", "m:\n  k: 1\nl: 3\n")],
            "a: &x\n  k: 2\nb:\n  m: *x\n  l: 3\n".into(),
            format!("replaced a.yml|replaced b.yml|note: b.yml {follows}"),
        ),
    ] {
        let result = back(text, &options, &changes).unwrap_or_else(|problem| panic!("{name}: {problem}"));
        assert_eq!(result.changed.text, expected, "{name}");
        assert_eq!(report(&result), expected_report, "{name}");
        if expected_report.contains("note:") {
            continue;
        }
        let again = back(&result.changed.text, &options, &changes).unwrap();
        assert_eq!(
            (again.changed.text.as_str(), again.parts.len()),
            (expected.as_str(), 0),
            "{name}, a second time"
        );
    }
}

#[test]
fn untouched_aliases_stay() {
    let anchors = "s: &s one\ny: &y [a, b]\nx: &x\n  k: 1\n  m: *y\nz: &z {v: 1}\nt: &t |+\n  one\n\n";
    for (name, part, change, expected) in [
        (
            "a value next to a merge key",
            "<<: *x\nl: 2\n",
            vec![("l: 2", "l: 3")],
            "<<: *x\nl: 3\n",
        ),
        (
            "a value inside a merge key",
            "<<: *x\nl: 2\n",
            vec![("k: 1", "k: 7")],
            "<<:\n  k: 7\n  m: *y\nl: 2\n",
        ),
        (
            "one of two",
            "p: *x\nq: *x\n",
            vec![("q:\n  k: 1", "q:\n  k: 2")],
            "p: *x\nq:\n  k: 2\n  m: *y\n",
        ),
        (
            "one of two on a line",
            "p: [*z, *y]\n",
            vec![("{v: 1}", "{v: 2}")],
            "p: [{v: 2}, *y]\n",
        ),
        (
            "another one on that line",
            "p: [*z, *y]\n",
            vec![("[a, b]", "[a, c]")],
            "p: [*z, [a, c]]\n",
        ),
        (
            "an item in front",
            "- *x\n- *z\n",
            vec![("- k: 1", "- new\n- k: 1")],
            "- new\n- *x\n- *z\n",
        ),
        (
            "an item at the end",
            "- *x\n- *z\n",
            vec![("- {v: 1}\n", "- {v: 1}\n- 5\n")],
            "- *x\n- *z\n- 5\n",
        ),
        (
            "odd spaces stay",
            "p:   *x   # why\nq: 1\n",
            vec![("q: 1", "q: 2")],
            "p:   *x   # why\nq: 2\n",
        ),
        (
            "only the layout",
            "p: *z\nq: 1\n",
            vec![("{v: 1}", "{v:   1}")],
            "p: *z\nq: 1\n",
        ),
        (
            "blanks at the end",
            "p: *x  \nq: *t \nr: 1\n",
            vec![("r: 1", "r: 2")],
            "p: *x  \nq: *t \nr: 2\n",
        ),
        (
            "blanks after a word",
            "p: *s  \nq: 1\n",
            vec![("q: 1", "q: 2")],
            "p: *s  \nq: 2\n",
        ),
        (
            "a comment beside block text",
            "p: *t # why\nq: 1\n",
            vec![("q: 1", "q: 2")],
            "p: *t # why\nq: 2\n",
        ),
        (
            "a comment in it",
            "p: *x\n",
            vec![("k: 1", "k: 1 # new")],
            "p:\n  k: 1 # new\n  m: *y\n",
        ),
    ] {
        let indented = |text: &str| text.lines().map(|line| format!("  {line}\n")).collect::<String>();
        let text = format!("{anchors}part:\n{}", indented(part));
        let tree = parse(&text).valid().unwrap();
        let plan = tree.plan_split(&SplitOptions::default()).unwrap();
        let mut content = plan.files().last().unwrap().part.text.clone();
        for (old, new) in change {
            assert!(content.contains(old), "{name}: {content}");
            content = content.replacen(old, new, 1);
        }
        let result = back(&text, &PutBackOptions::default(), &[("part.yml", &content)])
            .unwrap_or_else(|problem| panic!("{name}: {problem}"));
        assert_eq!(
            result.changed.text,
            format!("{anchors}part:\n{}", indented(expected)),
            "{name}"
        );
        let again = parse(&result.changed.text).valid().unwrap();
        let again = again.plan_split(&SplitOptions::default()).unwrap();
        let (found, wanted) = (parse(&again.files().last().unwrap().part.text), parse(&content));
        Expected::like(&Places::new(&wanted)).check(&found).unwrap();
    }
}

#[test]
fn a_comment_at_the_end_of_a_list_stays_with_it() {
    let pod = "spec:\n  containers:\n  - name: web\n  init:\n  - name: wait\n  volumes:\n  - name: data\n";
    let spec: Path = "spec".parse().unwrap();
    for deletes_missing in [false, true] {
        let options = PutBackOptions {
            split: SplitOptions {
                at: Some(&spec),
                ..SplitOptions::default()
            },
            deletes_missing,
            ..Default::default()
        };
        let wanted = "- name: web\n# ask Ada\n";
        let gone = if deletes_missing { "gone" } else { "- name: wait\n" };
        let changes = [("containers.yml", wanted), ("init.yml", gone)];
        let back = back(pod, &options, &changes).unwrap();
        let init = if deletes_missing {
            ""
        } else {
            "  init:\n  - name: wait\n"
        };
        let expected =
            format!("spec:\n  containers:\n  - name: web\n    # ask Ada\n{init}  volumes:\n  - name: data\n");
        assert_eq!(back.changed.text, expected);
        let tree = parse_plain(&expected);
        let again = tree.plan_split(&options.split).unwrap();
        assert_eq!(again.files()[0].part.text, "- name: web\n  # ask Ada\n");
        let files: Vec<_> = again
            .files()
            .iter()
            .map(|file| File::yaml(&file.name, file.part.text.replace("  # ask", "# ask")))
            .collect();
        let second = tree.put_back(&files, &options).unwrap();
        assert!(second.parts.is_empty() && second.changed.text == expected);
    }
}

#[test]
fn missing_parts_are_deleted_if_somebody_asks_for_it() {
    let services: Path = "services".parse().unwrap();
    let services = SplitOptions {
        at: Some(&services),
        ..SplitOptions::default()
    };
    let whole = SplitOptions::default();
    let renumbered =
        "note: the parts have other numbers in their names now, split again and remove the old parts that it names";
    let conf = ["conf/".to_string()];
    for (name, text, split, gone, folders, expected, expected_report) in [
        (
            "one part",
            SITE,
            services,
            vec!["db.yml"],
            &[][..],
            SITE.replace("\n  db:\n      image: postgres\n      # - below\n", ""),
            "removed db.yml".to_string(),
        ),
        (
            "first part with comments above the ---",
            "# one\n# two\n--- # three\na: 1\nb: 2\n",
            whole,
            vec!["a.yml"],
            &[],
            "---\nb: 2\n".into(),
            "removed a.yml|note: this comment goes too, because it was in a.yml: # one and 2 more lines".into(),
        ),
        (
            "part with the comment beside the key",
            SITE,
            services,
            vec!["web.yml"],
            &[],
            "# file\nname: demo\n\nservices:\n  db:\n      image: postgres\n      # - below\n\n# end\nvolumes:\n  data:\n".into(),
            "removed web.yml|note: this comment goes too, because it was in web.yml: # all".into(),
        ),
        (
            "items",
            "- 1\n- 2\n- 3\n- 4\n",
            whole,
            vec!["item-1.yml", "item-3.yml"],
            &[],
            "- 2\n- 4\n".into(),
            format!("removed item-1.yml|removed item-3.yml|{renumbered}"),
        ),
        (
            "first document",
            "a: 1\n---\nb: 1\n",
            whole,
            vec!["document-1.yml"],
            &[],
            "b: 1\n".into(),
            format!("removed document-1.yml|note: only one document is left|{renumbered}"),
        ),
        (
            "last document",
            "a: 1\n---\n# c\nb: 1\n",
            whole,
            vec!["document-2.yml"],
            &[],
            "a: 1\n".into(),
            "removed document-2.yml|note: only one document is left".into(),
        ),
        (
            "document between others",
            "a: 1\n---\nb: 1\n---\nc: 1\n",
            whole,
            vec!["document-2.yml"],
            &[],
            "a: 1\n---\nc: 1\n".into(),
            format!("removed document-2.yml|{renumbered}"),
        ),
        ("folder", "a: 1\nlogs/:\n", whole, vec![], &[], "a: 1\n".into(), "removed logs/".into()),
        (
            "last file of a folder",
            "a: 1\nconf/:\n  b: 2\n",
            whole,
            vec!["conf/b.yml"],
            &[],
            "a: 1\n".into(),
            "removed conf/b.yml|removed conf/".into(),
        ),
        (
            "last file of a folder below a comment",
            "a: 1\n\n# c\n\nconf/:\n  b: 2\n",
            whole,
            vec!["conf/b.yml"],
            &[],
            "a: 1\n".into(),
            "removed conf/b.yml|removed conf/|note: this comment goes too, because it was in conf/: # c".into(),
        ),
        (
            "last file of a folder that stays",
            "a: 1\nconf/:\n  b: 2\n",
            whole,
            vec!["conf/b.yml"],
            &conf,
            "a: 1\nconf/: {}\n".into(),
            "removed conf/b.yml".into(),
        ),
        (
            "last part in brackets with a comment behind them",
            "{a: 1, b: 1} # c\n",
            whole,
            vec!["b.yml"],
            &[],
            "{a: 1}\n".into(),
            "removed b.yml|note: this comment goes too, because it was in b.yml: # c".into(),
        ),
        (
            "last part above three dots",
            "a: 1\nb: 1\n...\n# c\n",
            whole,
            vec!["b.yml"],
            &[],
            "a: 1\n...\n".into(),
            "removed b.yml|note: this comment goes too, because it was in b.yml: # c".into(),
        ),
    ] {
        let changes: Vec<_> = gone.iter().map(|name| (*name, "gone")).collect();
        let options = PutBackOptions { split, folders, deletes_missing: false };
        assert_eq!(back(text, &options, &changes).unwrap_err().code, "missing-parts", "{name}");
        let result = back(text, &PutBackOptions { deletes_missing: true, ..options }, &changes);
        let result = result.unwrap_or_else(|problem| panic!("{name}: {problem}"));
        assert_eq!((result.changed.text.as_str(), report(&result)), (expected.as_str(), expected_report), "{name}");
    }
}

#[test]
fn comments_that_go_with_a_missing_part_are_named_with_their_old_line() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    let text = "web:\n  a: 1\n  b: 2\n\n# --- databases ---\n\ndb:\n  c: 3\n# cache:\n\nend: 1\n";
    let found = back(text, &options, &[("web.yml", "a: 1\n"), ("db.yml", "gone")]).unwrap();
    assert_eq!(found.changed.text, "web:\n  a: 1\n\nend: 1\n");
    let notes: Vec<_> = found
        .changed
        .notes
        .iter()
        .map(|note| (note.place.unwrap().line, note.message.as_str()))
        .collect();
    assert_eq!(
        notes,
        [
            (
                5,
                "this comment goes too, because it was in db.yml: # --- databases ---"
            ),
            (9, "the comment below db goes with it: # cache:"),
        ]
    );
}

#[test]
fn a_folder_with_another_file_stays() {
    let options = PutBackOptions {
        deletes_missing: true,
        ..Default::default()
    };
    for (text, changes, expected) in [
        (
            "config/:\n  a: 1\nb: 2\n",
            vec![("config/a.yml", "gone"), ("config/c.yml", "3\n")],
            "config/:\n  c: 3\nb: 2\n",
        ),
        (
            "config/:\n  a: 1\nb: 2\n",
            vec![("config/a.yml", "gone"), ("config/deep/c.yml", "3\n")],
            "config/:\n  deep/c: 3\nb: 2\n",
        ),
        // the same folder twice
        (
            "./x/:\n  a: 1\nx/:\n  b: 2\n",
            vec![("x/a.yml", "gone")],
            "./x/: {}\nx/:\n  b: 2\n",
        ),
        // a file that is no part
        (
            "config/:\n  a: 1\nb: 2\n",
            vec![("config/a.yml", "gone"), ("config/notes.txt", "x")],
            "b: 2\n",
        ),
    ] {
        let changed = back(text, &options, &changes).unwrap().changed;
        assert_eq!(changed.text, expected, "{text:?}");
    }
}

#[test]
fn a_text_and_a_new_part_never_share_a_key() {
    let options = PutBackOptions::default();
    for (text, changes, expected) in [
        (
            "a: 1\nrun:\n  __RAW: x\n",
            vec![("run.yml", "2\n")],
            "a: 1\nrun:\n  __RAW: x\nrun.yml: 2\n",
        ),
        (
            "a: 1\nb: 1\nc:\n  __RAW: x\n",
            vec![("d", "y"), ("d.yml", "2\n")],
            "a: 1\nb: 1\nc:\n  __RAW: x\nd:\n  __RAW: |-\n    y\nd.yml: 2\n",
        ),
    ] {
        assert_eq!(back(text, &options, &changes).unwrap().changed.text, expected);
    }
}

#[test]
fn what_cannot_go_back_is_explained() {
    let import = |_: &str| Ok("content".to_string());
    let c: Path = "c".parse().unwrap();
    let whole = SplitOptions::default();
    for (name, text, split, changes, expected) in [
        (
            "missing part",
            "a: 1\nb: 2\n",
            whole,
            vec![("a.yml", "gone")],
            "the part a.yml is missing",
        ),
        (
            "missing parts",
            "a: 1\nb: 2\nc: 3\n",
            whole,
            vec![("a.yml", "gone"), ("c.yml", "gone")],
            "2 parts are missing: a.yml, c.yml",
        ),
        (
            "another folder",
            "a: 1\nb: 2\n",
            whole,
            vec![("a.yml", "gone"), ("b.yml", "gone"), ("c.yml", "1\n")],
            "none of the parts is there, the first would be a.yml",
        ),
        ("no YAML", "a: 1\n", whole, vec![("a.yml", "b: c: d\n")], "a.yml: "),
        (
            "several documents",
            "a: 1\n",
            whole,
            vec![("a.yml", "1\n---\n2\n")],
            "a.yml: the text has several documents",
        ),
        (
            "lost anchor",
            "a: &x 1\nb: 2\nc: *x\n",
            whole,
            vec![("a.yml", "2\n")],
            "a.yml: the anchor &x is gone, but line 3 uses it",
        ),
        (
            "alias from another part",
            "a: &x 1\nb: 2\n",
            whole,
            vec![("b.yml", "*x\n")],
            "b.yml: the alias \"*x\" has no anchor before it",
        ),
        (
            "text of another file",
            "a: {__IMPORT: x}\n",
            SplitOptions {
                import: Some(&import),
                ..whole
            },
            vec![("a", "other")],
            "comes from another file (__IMPORT)",
        ),
        (
            "new object with another name",
            "apiVersion: v1\nkind: A\nmetadata: {name: x}\n---\na: 1\n",
            whole,
            vec![("new.yml", "apiVersion: v1\nkind: A\nmetadata: {name: y}\n")],
            "the new file new.yml would get the name a-y.yml from a split",
        ),
        (
            "new item with another name",
            "- 1\n",
            whole,
            vec![("new.yml", "2\n")],
            "would get the name item-2.yml",
        ),
        (
            "same name twice",
            "a: 1\n",
            whole,
            vec![("A.yml", "2\n")],
            "give the same file",
        ),
        (
            "pattern without the key",
            "a: {b: 1}\n",
            SplitOptions {
                name_pattern: Some("{b}.yml"),
                ..whole
            },
            vec![("2.yml", "b: 2\n")],
            "its key cannot be known from its name and the pattern {b}.yml",
        ),
        (
            "pattern that changed the keys",
            "/a: 1\n",
            SplitOptions {
                name_pattern: Some("{key}.yml"),
                ..whole
            },
            vec![("-b.yml", "2\n")],
            "its key cannot be known",
        ),
        (
            "through an alias",
            "a: &x {b: 1}\nc: *x\n",
            SplitOptions { at: Some(&c), ..whole },
            vec![("b.yml", "2\n")],
            "change it at the anchor &x on line 1",
        ),
        (
            "folder through an alias",
            "a: &x {b: 1}\nc/: *x\n",
            whole,
            vec![("c/b.yml", "2\n")],
            "change it at the anchor &x on line 1",
        ),
        (
            "nothing in a document",
            "a: 1\n---\nb: 1\n",
            whole,
            vec![("document-2.yml", "\n")],
            "document-2.yml: there is no value in the file, but a document needs one",
        ),
        (
            "nothing in a new document",
            "a: 1\n---\nb: 1\n...\n# t\n",
            whole,
            vec![("document-3.yml", "---\n")],
            "the new file document-3.yml cannot be added: there is no value in the file, but a document needs one",
        ),
        (
            "only a comment in a document without ---",
            "a: 1\n---\nb: 1\n",
            whole,
            vec![("document-1.yml", "# later\n")],
            "document-1.yml: there is no value in the file, but a document needs one",
        ),
        (
            "only a comment in a document with lines with %",
            "%YAML 1.2\n---\na: 1\n---\nb: 1\n",
            whole,
            vec![("document-1.yml", "# later\n")],
            "document-1.yml: there is no value in the file, but a document needs one",
        ),
        (
            "a part that becomes a text",
            "- a\n",
            whole,
            vec![("item-1.yml", "__RAW: b\n")],
            "item-1.yml would be read as a text by the next split",
        ),
        (
            "comment inside braces",
            "{a: 1}\n",
            whole,
            vec![("a.yml", "# c\n1\n")],
            "a comment cannot be written around a value inside",
        ),
    ] {
        let problem = back(
            text,
            &PutBackOptions {
                split,
                ..Default::default()
            },
            &changes,
        )
        .unwrap_err()
        .to_string();
        assert!(problem.contains(expected), "{name}: {problem}");
    }
}

#[test]
fn a_part_with_a_new_alias_needs_its_anchor() {
    let options = PutBackOptions::default();
    let back = |text: &str, part: &str| back(text, &options, &[("b.yml", part)]);
    for text in ["a: 1\nb: 1\n", "a: *x\nb: 1\n", "a: 1\nb: 1\nc: &x 2\n"] {
        let problem = back(text, "k: [*x]\n").unwrap_err();
        assert_eq!(problem.code, "unknown-alias", "{text:?}: {problem}");
        assert!(
            problem.message.starts_with("b.yml: the alias \"*x\" has no anchor"),
            "{problem}"
        );
    }
    let changed = back("a: *x\nb: 1\n", "2\n").unwrap().changed;
    assert_eq!(changed.text, "a: *x\nb: 2\n");
}

#[test]
fn the_result_is_for_all_programs() {
    for (text, name, content, expected) in [
        ("{a: 1}\n", "a.yml", ":b\n", "{a: \":b\"}\n"),
        ("{a: 1}\n", "a.yml", "b?\n", "{a: \"b?\"}\n"),
        ("{a: 1}\n", "a.yml", "&x ?b\n", "{a: &x \"?b\"}\n"),
        ("{a: 1}\n", "a.yml", "!b\n", "{a: !b }\n"),
        ("- a\t\n", "item-1.yml", "", "-\n"),
        ("? a\n: b\t\n", "a.yml", "", "? a\n:\n"),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 1\n",
            "document-2.yml",
            "b: 2\n",
            "a: 1\n...\n---\nb: 2\n",
        ),
        (
            "%YAML 1.2\n---\na: 1\n---\nb: 1\n",
            "document-1.yml",
            "a: 2\n",
            "a: 2\n---\nb: 1\n",
        ),
    ] {
        let changed = back(text, &PutBackOptions::default(), &[(name, content)]).unwrap();
        assert_eq!(changed.changed.text, expected, "{text:?}");
    }
}

#[test]
fn a_second_time_nothing_changes() {
    for (text, name, content, expected) in [
        ("a\n...\nb\n", "document-2.yml", "# c\n...\nd\n", "a\n...\n# c\nd\n"),
        (
            "---\na: 1\n---\nb: 2\n",
            "document-1.yml",
            "# off\n...\n# end\n",
            "---\n# off\n# end\n---\nb: 2\n",
        ),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 2\n---\nc: 3\n",
            "document-2.yml",
            "# off\n...\n# end\n",
            "a: 1\n...\n---\n# off\n# end\n---\nc: 3\n",
        ),
        (
            "a: 1\n...\n# c\n%YAML 1.2\n---\n# d\n",
            "document-2.yml",
            "# a\n...\n# b\n%YAML 1.2\n---\n# end\n",
            "a: 1\n...\n# a\n# b\n%YAML 1.2\n---\n# end\n",
        ),
        (
            "a: 1\n...\n%TAG ! !x\n---\n# d\n",
            "document-2.yml",
            "# a\n... # b\n%TAG ! !x\n---\n# end\n",
            "a: 1\n...\n# a\n# b\n%TAG ! !x\n---\n# end\n",
        ),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 2\n",
            "document-2.yml",
            "# c\n\n...\n\nd: 4\n",
            "a: 1\n...\n---\n# c\n\nd: 4\n",
        ),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 2\n",
            "document-2.yml",
            "... # c\n\nd: 4\n",
            "a: 1\n...\n---\n# c\nd: 4\n",
        ),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 2\n---\nc: 3\n",
            "document-2.yml",
            "d: 4\n...\n# end\n",
            "a: 1\n...\n---\nd: 4\n# end\n---\nc: 3\n",
        ),
        (
            "a: 1\n...\n# c\n%YAML 1.2\n---\n# d\n---\nc: 3\n",
            "document-2.yml",
            "%YAML 1.2\n---\n... # a\n# b\n",
            "a: 1\n...\n%YAML 1.2\n---\n# a\n# b\n---\nc: 3\n",
        ),
        (
            "%YAML 1.2\n---\na: 1\n---\nb: 2\n",
            "document-1.yml",
            "d: 4\n...\n# end\n",
            "d: 4\n# end\n---\nb: 2\n",
        ),
        (
            "%YAML 1.2\n---\na: 1\n---\nb: 2\n",
            "document-1.yml",
            "---\n# off\n...\n# end\n",
            "---\n# off\n# end\n---\nb: 2\n",
        ),
        // line by line, the new comment would get into the document above
        (
            "a: 1\n...\n%YAML 1.2\n---\nx: 1\n...\n# t\n",
            "document-2.yml",
            "# new\n# t\n%YAML 1.1\n---\ny: 2\n",
            "a: 1\n...\n# new\n# t\n%YAML 1.1\n---\ny: 2\n...\n",
        ),
        // the empty line belongs to the comment above the key
        ("# d\n\nb:\n\n", "b.yml", "# new\n# d\n\n", "# new\n# d\nb:\n\n"),
        // the only \r\n goes with the old value
        ("a: 1\r\n  2\nb: *x", "a.yml", "", "a:\nb: *x"),
        ("a: |", "b.yml", "1\n", "a: |\nb: 1"),
        ("a: 1\nb: 2", "b.yml", "|\n  x\n    \n", "a: 1\nb: |\n  x\n    \n"),
    ] {
        assert_eq!(put_twice(text, SplitBy::Auto, name, content), expected, "{text:?}");
    }
}

/// The text after the first time. The second time changes nothing.
fn put_twice(text: &str, by: SplitBy, name: &str, content: &str) -> String {
    let split = SplitOptions {
        by,
        ..Default::default()
    };
    let options = PutBackOptions {
        split,
        ..Default::default()
    };
    let tree = parse(text).valid().unwrap();
    let plan = tree.plan_split(&split).unwrap();
    let mut files: Vec<File> = plan
        .files()
        .iter()
        .filter(|file| file.name != name)
        .map(|file| File::yaml(&file.name, &file.part.text))
        .collect();
    files.push(File::yaml(name, content));
    let first = tree.put_back(&files, &options).unwrap().changed;
    assert_eq!(first.notes, [], "{text:?}");
    let second = parse(&first.text).put_back(&files, &options).unwrap();
    assert_eq!(second.changed.text, first.text, "{text:?}");
    assert_eq!(second.parts, [], "{text:?}");
    first.text
}

#[test]
fn a_part_replaces_a_document_with_its_lines_with_percent_signs() {
    for (text, name, content, expected) in [
        // the empty line of the file becomes a part of the text
        (
            "%YAML 1.2\n---\nb: |\n  t\n\n",
            "document-1.yml",
            "%YAML 1.2\n---\nb: |+\n  u\n\n...\n",
            "%YAML 1.2\n---\nb: |+\n  u\n\n",
        ),
        (
            "%YAML 1.2\n---\nnote: |\n  t\n\n...\n---\nc: 3\n",
            "document-1.yml",
            "%YAML 1.2\n---\nnote: |+\n  u\n\n...\n",
            "%YAML 1.2\n---\nnote: |+\n  u\n\n...\n---\nc: 3\n",
        ),
        // the comment behind the ... goes
        (
            "%YAML 1.2\n---\nb: 2\n...\n# r\n",
            "document-1.yml",
            "%YAML 1.2\n---\n- 1\n...\n",
            "%YAML 1.2\n---\n- 1\n...\n",
        ),
        (
            "%YAML 1.2\n---\nb: 2\n...\n# r\n",
            "document-1.yml",
            "%YAML 1.2\n---\n- 1\n",
            "%YAML 1.2\n---\n- 1\n...\n",
        ),
        (
            "%YAML 1.2\n---\nb: 2\n\n...\n# only\n",
            "document-1.yml",
            "%YAML 1.2\n---\nb: 5\n...\n",
            "%YAML 1.2\n---\nb: 5\n\n...\n",
        ),
        (
            "a: 1\n...\n# t\n%YAML 1.2\n# in\n---\nx\n\n...\n# only\n",
            "document-2.yml",
            "y\n...\n",
            "a: 1\n...\n---\ny\n\n...\n",
        ),
        // the line with % goes, and what the part has below its --- stays
        (
            "a: 1\n...\n%YAML 1.2\n---\n\n# d\nx\n...\n# only\n",
            "document-2.yml",
            "---\n# d\ny\n...\n",
            "a: 1\n...\n---\n# d\ny\n...\n",
        ),
        (
            "a: 1\n...\n%YAML 1.2\n---\nb: 2\n",
            "document-2.yml",
            "--- # m\n\n# d\nd: 4\n...\n",
            "a: 1\n...\n--- # m\n\n# d\nd: 4\n",
        ),
        // the comment that is still there stays where it is
        (
            "%YAML 1.2\n---\nb: 2\n...\n\n# only\n\n# two\n",
            "document-1.yml",
            "%YAML 1.2\n---\nb: 2\n\n# two\n",
            "%YAML 1.2\n---\nb: 2\n...\n\n\n# two\n",
        ),
        // only an empty line is new, which has no place next to the ... of the file
        (
            "# h\n...\n%YAML 1.2\n---\nb: 2\n",
            "document-1.yml",
            "# h\n\n...\n%YAML 1.2\n---\nb: 2\n",
            "# h\n...\n%YAML 1.2\n---\nb: 2\n",
        ),
        // no line break at the end
        (
            "# h\n...\n%YAML 1.2\n---\nb: 2",
            "document-1.yml",
            "- 1\n...\n",
            "...\n- 1",
        ),
        // below such a text the comment would become a part of it
        (
            "%YAML 1.2\n---\nx\n---\nc: 3\n",
            "document-1.yml",
            "# d\n|\n...\n# end\n",
            "# end\n# d\n|\n---\nc: 3\n",
        ),
        (
            "%YAML 1.2\n---\nx\n---\nc: 3\n",
            "document-1.yml",
            "|\n# text\n...\n# end\n",
            "# end\n|\n# text\n---\nc: 3\n",
        ),
        // also without such lines, if no other way is left
        (
            "\u{feff}  b: 2\n# below\n",
            "document-1.yml",
            "z: 1\nb: 2\n# below\n",
            "\u{feff}z: 1\nb: 2\n# below\n",
        ),
        // nothing but comments
        (
            "%YAML 1.2\n---\nx\n---\nc: 3\n",
            "document-1.yml",
            "%YAML 1.2\n# in\n---\n...\n# end\n",
            "%YAML 1.2\n# in\n---\n# end\n---\nc: 3\n",
        ),
    ] {
        assert_eq!(
            put_twice(text, SplitBy::Document, name, content),
            expected,
            "{content:?} in {text:?}"
        );
    }
}

#[test]
fn a_new_part_brings_its_own_lines_with_percent_signs() {
    let text = "a: 1\n...\n%YAML 1.2\n---\n";
    for (new, expected) in [
        ("b: 5\n", "---\nb: 5\n"),
        ("b: 5\n...\n", "---\nb: 5\n"),
        ("%YAML 1.2\n---\nb: 5\n...\n", "%YAML 1.2\n---\nb: 5\n"),
        (
            "# c\n%TAG !e! tag:e.com,2000:\n# d\n---\nb: !e!x 5\n",
            "# c\n%TAG !e! tag:e.com,2000:\n# d\n---\nb: !e!x 5\n",
        ),
    ] {
        assert_eq!(
            put_twice(text, SplitBy::Document, "document-2.yml", new),
            format!("a: 1\n...\n{expected}"),
            "{new:?}"
        );
    }
    // the same value in another document keeps its spaces
    let text = "b:   5\n...\n%YAML 1.2\n---\n";
    let text = put_twice(text, SplitBy::Document, "document-2.yml", "b: 5\n");
    assert_eq!(text, "b:   5\n...\n---\nb: 5\n");
    // a new entry only gets its place
    let text = "%YAML 1.2\n---\na: 1\n\n";
    let found = back(text, &PutBackOptions::default(), &[("b.yml", "# c\n# d\n")]).unwrap();
    assert_eq!(found.changed.text, "%YAML 1.2\n---\na: 1\nb:\n  # c\n  # d\n\n");
}

#[test]
fn a_new_text_at_the_first_column_stays_further_right() {
    let text = put_twice("a: 1\n", SplitBy::Document, "document-2.yml", "|\ntext\n");
    assert_eq!(text, "a: 1\n---\n|\n  text\n");
}

#[test]
fn empty_lines_below_a_last_comment_stay() {
    let text = "%YAML 1.2\n---\na: 1\n...\n\n# t\n\n\n";
    for (content, expected) in [
        ("%YAML 1.2\n---\na: 1\n# t\n\n\n...\n", text),
        (
            "%YAML 1.2\n---\na: 5\n# t\n\n\n...\n",
            "%YAML 1.2\n---\na: 5\n...\n\n# t\n\n\n",
        ),
        (
            "%YAML 1.2\n---\na: 5\n# t\n\n\n",
            "%YAML 1.2\n---\na: 5\n...\n\n# t\n\n\n",
        ),
        // somebody deleted them
        ("%YAML 1.2\n---\na: 1\n# t\n", "%YAML 1.2\n---\na: 1\n...\n\n# t\n"),
        // the last line is another one
        ("%YAML 1.2\n---\na: 1\n# u\n\n\n", "%YAML 1.2\n---\na: 1\n...\n\n# u\n"),
    ] {
        assert_eq!(
            put_twice(text, SplitBy::Document, "document-1.yml", content),
            expected,
            "{content:?}"
        );
    }
    // only the layout above the comment is new
    for (text, content, expected) in [
        ("a: 1\n...\n# t\n\n", "a: 1\n\n# t\n\n", "a: 1\n\n# t\n...\n\n"),
        ("a: 1\n...\n# t\n", "a: 1\n\n# t\n", "a: 1\n\n# t\n...\n"),
        ("a: 1\n...\n# t\n\n", "a: 1\n  # t\n\n", "a: 1\n  # t\n...\n\n"),
    ] {
        let after = put_twice(text, SplitBy::Document, "document-1.yml", content);
        assert_eq!(after, expected, "{content:?} in {text:?}");
    }
    // these are a part of the text
    let text = put_twice("|+\n  x\n\n", SplitBy::Document, "document-1.yml", "# c\n|+\n  x\n\n");
    assert_eq!(text, "# c\n|+\n  x\n\n");
}

/// A part has only one kind.
#[test]
fn a_line_that_is_not_changed_keeps_its_line_break() {
    let percent = "%YAML 1.2\n---\na: 1\r\nb: 2\r\nc: 3\r\n";
    for (text, content, expected) in [
        (percent, "%YAML 1.2\n---\na: 1\nb: 2\nc: 3\n...\n", percent.to_string()),
        (
            percent,
            "%YAML 1.2\n---\na: 1\nb: 5\nc: 3\n...\n",
            percent.replace("b: 2", "b: 5"),
        ),
        (
            "a: 1\nb: 2\r\nc: 3\nd: 4\r\ne: 5\n",
            "a: 9\nb: 2\nc: 3\nd: 4\ne: 5\n",
            "a: 9\nb: 2\r\nc: 3\nd: 4\r\ne: 5\n".to_string(),
        ),
    ] {
        let after = put_twice(text, SplitBy::Document, "document-1.yml", content);
        assert_eq!(after, expected, "{content:?} in {text:?}");
    }
}

#[test]
fn a_comment_below_three_dots_stays_above_a_new_document() {
    for (text, new, expected) in [
        ("a: 1\n...\n# t\n", "b: 2\n", "a: 1\n...\n# t\n...\n---\nb: 2\n"),
        (
            "a: 1\n... # t",
            "b: 2\n...\n# end\n",
            "a: 1\n... # t\n---\nb: 2\n# end\n",
        ),
        ("a: 1\n...\n", "b: 2\n", "a: 1\n...\n---\nb: 2\n"),
        // it is closed already
        ("a: 1\n...\n# t\n...\n", "b: 2\n", "a: 1\n...\n# t\n...\n---\nb: 2\n"),
        (
            "a: 1\r\n...\r\n# t\r\n",
            "b: 2\n",
            "a: 1\r\n...\r\n# t\r\n...\r\n---\r\nb: 2\r\n",
        ),
    ] {
        assert_eq!(
            put_twice(text, SplitBy::Document, "document-2.yml", new),
            expected,
            "{text:?}"
        );
    }
    // the last document is open, and the comment is its own
    let text = "a: 1\n...\n---\nb: 2\n# c\n";
    assert_eq!(
        put_twice(text, SplitBy::Document, "document-3.yml", "d: 4\n"),
        format!("{text}---\nd: 4\n")
    );
    // an empty document is only filled with a value
    assert_eq!(
        put_twice("a: 1\n---\n", SplitBy::Document, "document-2.yml", "# only\n"),
        "a: 1\n---\n---\n# only\n"
    );
}
