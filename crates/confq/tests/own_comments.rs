//! The comments at a value: `--comments`, the field in JSON, and the notes about warnings.

#[cfg(test)]
mod workplace;

use workplace::Workplace;
use workplace::json::{Json, read_json};

const SHOP: &str = "\
# the shop
name: shop

# made by the release script, do not edit
image:
  repository: ghcr.io/shop/web  # our own registry
  tag: '1.9'
spec:
  replicas: 5  # never less than 3
  # password: hunter2
  strategy: Recreate
  # each pod takes 20 of them
  # and the database allows 100
  pool: 20
  env:
  - name: DB_PASSWORD
    value: x  # do not use swordfish again
";

const ENV: &str = "# for the shop\n\n# do not change the port\nPORT=80\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("shop.yml", SHOP),
        (".env", ENV),
        ("app.ini", "[web]\n; never above 9\nport = 8\n"),
    ])
}

const NOT_SHOWN: &str = "this comment is not shown, because it could be an old value or a password";

/// The comments of the first entry in a list, as `LINE TEXT`.
fn comments(list: &Json) -> Vec<String> {
    let Some(Json::Map(fields)) = list.list().first() else {
        return Vec::new();
    };
    let found = fields.iter().find(|(name, _)| name == "comments");
    let one = |comment: &Json| {
        let text = match comment.get("text") {
            Json::Text(text) => text.as_str(),
            _ => "null",
        };
        format!("{} {text}", comment.get("line").number())
    };
    found.map_or(Vec::new(), |(_, comments)| comments.list().iter().map(one).collect())
}

#[test]
fn get_prints_the_comments_in_front_of_the_value() {
    let place = place();
    for (file, path, output) in [
        ("shop.yml", "spec.replicas", "# never less than 3\n5\n"),
        (
            "shop.yml",
            "spec.pool",
            "# each pod takes 20 of them\n# and the database allows 100\n20\n",
        ),
        ("shop.yml", "image.tag", "1.9\n"),
        (
            "shop.yml",
            "image",
            "# made by the release script, do not edit\nrepository: ghcr.io/shop/web  # our own registry\ntag: '1.9'\n",
        ),
        (".env", "PORT", "# do not change the port\n80\n"),
        ("app.ini", "web.port", "; never above 9\n8\n"),
    ] {
        place.run(&["get", file, path, "--comments"]).expect(0, output, &[]);
    }
    for (path, line) in [("spec.strategy", 10), ("spec.env[0].value", 17)] {
        let ran = place.run(&["get", "shop.yml", path, "--comments"]);
        ran.says(0, &[&format!("note: shop.yml: line {line}: {NOT_SHOWN}")]);
        assert!(!ran.output.contains('#'), "{}", ran.output);
    }
    let every = place.run(&["get", "shop.yml", "[**].replicas", "--comments"]);
    every.expect(0, "# never less than 3\n5\n", &[]);
    // without the flag, nothing is different
    place.run(&["get", "shop.yml", "spec.replicas"]).expect(0, "5\n", &[]);
    let message = "--comments prints the comments with a value, and --path prints no value";
    place
        .run(&["get", "shop.yml", "spec.replicas", "--comments", "--path"])
        .expect(2, "", &[message]);
}

#[test]
fn paths_has_the_comments_in_the_last_column() {
    let place = place();
    let lines = [
        "name\tshop\t# the shop",
        "image\t{2 keys}\t# made by the release script, do not edit",
        "image.repository\tghcr.io/shop/web\t# our own registry",
        "image.tag\t1.9",
        "spec.replicas\t5\t# never less than 3",
        "spec.strategy\tRecreate",
        "spec.pool\t20\t# each pod takes 20 of them\\n# and the database allows 100",
        "spec.env[0].name\tDB_PASSWORD",
        "spec.env[0].value\tx",
    ];
    let ran = place.run(&["paths", "shop.yml", "--comments"]);
    ran.expect(0, &(lines.join("\n") + "\n"), &[&format!("lines 10, 17: {NOT_SHOWN}")]);
    let ran = place.run(&["paths", "shop.yml", "image", "--comments", "--format", "json"]);
    let list = read_json(&ran.output);
    assert_eq!(list.list().len(), 3);
    assert_eq!(comments(&list), ["4 # made by the release script, do not edit"]);
    assert!(ran.output.contains("\"entries\": 2"), "{}", ran.output);
    let names = place.run(&["paths", ".env", "--comments"]);
    names.says(0, &["only names are listed"]);
    assert_eq!(names.output, "PORT\t# do not change the port\n");
}

#[test]
fn json_has_the_comments_of_a_value() {
    let place = place();
    let of = |arguments: &[&str]| {
        comments(&read_json(
            &place.run(&[arguments, &["--format", "json"]].concat()).output,
        ))
    };
    assert_eq!(of(&["get", "shop.yml", "spec.replicas"]), ["9 # never less than 3"]);
    assert_eq!(of(&["paths", "shop.yml", "spec.strategy"]), ["10 null"]);
    assert_eq!(of(&["get", "shop.yml", "image.tag"]), Vec::<String>::new());
    // nobody sees them in .env and INI files without asking
    for (file, path, comment) in [
        (".env", "PORT", "3 # do not change the port"),
        ("app.ini", "web.port", "2 ; never above 9"),
    ] {
        assert_eq!(of(&["get", file, path]), Vec::<String>::new());
        assert_eq!(of(&["paths", file, path]), Vec::<String>::new());
        assert_eq!(of(&["get", file, path, "--comments"]), [comment]);
    }
}

#[test]
fn a_change_has_its_comments_in_json() {
    let place = place();
    let of = |arguments: &[&str]| {
        let ran = place.run(&[arguments, &["-n", "--format", "json"]].concat());
        comments(read_json(&ran.output).get("changes"))
    };
    let replicas = ["9 # never less than 3"];
    assert_eq!(of(&["set", "shop.yml", "spec.replicas", "2"]), replicas);
    assert_eq!(of(&["delete", "shop.yml", "spec.replicas"]), replicas);
    assert_eq!(of(&["rename", "shop.yml", "spec.replicas", "count"]), replicas);
    assert_eq!(of(&["move", "shop.yml", "spec.replicas", "replicas"]), replicas);
    assert_eq!(of(&["set", "shop.yml", "spec.env[0].value", "y"]), ["17 null"]);
    // who changes the tag has to know what stands above the image
    assert_eq!(
        of(&["set", "shop.yml", "image.tag", "2"]),
        ["4 # made by the release script, do not edit"]
    );
    assert_eq!(of(&["set", "shop.yml", "spec.new", "1"]), Vec::<String>::new());
    assert_eq!(of(&["set", ".env", "PORT", "81"]), Vec::<String>::new());
    // the new place has them too, with its own line
    let moved = place.run(&["move", "shop.yml", "spec.replicas", "replicas", "--format", "json"]);
    let changes = read_json(&moved.output);
    let last = Json::List(changes.get("changes").list().iter().skip(1).cloned().collect());
    assert_eq!(comments(&last), ["18 # never less than 3"]);
    assert_eq!(
        place.read("shop.yml").lines().nth(17),
        Some("replicas: 5  # never less than 3")
    );
}

#[test]
fn a_change_has_a_note_only_for_a_warning() {
    let place = place();
    let note = |line: usize, text: &str| format!("shop.yml: line {line}: this comment looks like a warning: {text}");
    let (replicas, image) = (
        note(9, "# never less than 3"),
        note(4, "# made by the release script, do not edit"),
    );
    for (arguments, notes) in [
        (vec!["set", "shop.yml", "spec.replicas", "2"], vec![&replicas]),
        (vec!["set", "shop.yml", "image.tag", "2"], vec![&image]),
        (vec!["set", "shop.yml", "[**].replicas", "2"], vec![&replicas]),
        (
            vec!["delete", "shop.yml", "image", "spec.replicas"],
            vec![&image, &replicas],
        ),
        (vec!["rename", "shop.yml", "spec.replicas", "count"], vec![&replicas]),
        (vec!["move", "shop.yml", "spec.replicas", "replicas"], vec![&replicas]),
        (vec!["set", "shop.yml", "spec.pool", "10"], vec![]),
        (vec!["set", "shop.yml", "name", "x"], vec![]),
        // nothing changes
        (vec!["set", "shop.yml", "spec.replicas", "5"], vec![]),
    ] {
        let ran = place.run(&[&arguments[..], &["-n"]].concat());
        assert_eq!(ran.code, 0, "{}", ran.messages);
        let found: Vec<&str> = ran.messages.lines().filter(|line| line.contains("warning")).collect();
        let expected: Vec<String> = notes.iter().map(|note| format!("note: {note}")).collect();
        assert_eq!(found, expected, "{arguments:?}");
    }
    let hidden = "this comment looks like a warning, but it is not shown, because it could have a password in it";
    for (file, path, line) in [
        ("shop.yml", "spec.env[0].value", 17),
        (".env", "PORT", 3),
        ("app.ini", "web.port", 2),
    ] {
        let ran = place.run(&["set", file, path, "9"]);
        ran.says(0, &[&format!("note: {file}: line {line}: {hidden}")]);
        assert!(!ran.messages.contains("swordfish"), "{}", ran.messages);
    }
    // the value of --stdin is a password, whatever its name is
    let ran = place.run_with("y", &["set", "shop.yml", "spec.replicas", "--stdin"]);
    ran.says(0, &[&format!("line 9: {hidden}")]);
}

/// Only the comment in the first line is about the whole file.
#[test]
fn a_warning_beside_a_value_counts_below_a_comment_at_the_top() {
    for (text, is_warned) in [
        ("# The shop\nreplicas: 5 # never less than 3\n", true),
        ("# never less than 3\nreplicas: 5 # three pods\n", false),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let ran = place.run(&["set", "a.yml", "replicas", "2", "-n"]);
        let has_note = ran
            .messages
            .contains("line 2: this comment looks like a warning: # never less than 3");
        assert_eq!((ran.code, has_note), (0, is_warned), "{}", ran.messages);
    }
}

#[test]
fn many_files_have_only_a_few_notes() {
    let files: Vec<String> = (1..=8).map(|number| format!("k/{number}.yml")).collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|name| (name.as_str(), "a: 1 # never above 9\n"))
        .collect();
    let place = Workplace::new(&files);
    let ran = place.run(&["set", "k", "a", "2"]);
    let count = ran
        .messages
        .matches("this comment looks like a warning: # never above 9")
        .count();
    assert_eq!(count, 5, "{}", ran.messages);
    ran.says(0, &["note: 3 more comments at changed values look like a warning"]);
}

#[test]
fn a_generated_file_has_one_note_for_the_comment_at_its_top() {
    let text = "---\n# Made by a script\n\n# DO NOT EDIT\na: 1 # never above 9\nb:\n  # do not edit\n  c: 1\n";
    let place = Workplace::new(&[("a.yml", text)]);
    let ran = place.run(&["set", "a.yml", "a", "2", "b.c", "3", "-n"]);
    let notes: Vec<&str> = ran.messages.lines().filter(|line| line.starts_with("note: ")).collect();
    let warning =
        |line: usize, text: &str| format!("note: a.yml: line {line}: this comment looks like a warning: {text}");
    assert_eq!(notes.len(), 3, "{}", ran.messages);
    ran.says(
        0,
        &[
            &warning(5, "# never above 9"),
            &warning(7, "# do not edit"),
            "note: a.yml: the comment at the top says that this file is generated or not to be edited",
        ],
    );
}
