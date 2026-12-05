//! The comments at a value: `--comments` and the field in JSON.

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
