//! `split`, `check` and `combine --into` with `--json`: a JSON file and its `.json` parts.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const SETTINGS: &str = r#"// for everybody
{
  // what the browsers get
  "compilerOptions": {
    "target": "es5", // old browsers
    /* Modules,
       all of them */
    "module": "commonjs",
    "strict": true
  },
  "include": ["src/**/*"]
}
"#;

#[test]
fn a_json_file_goes_apart_and_back() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS)]);
    place
        .run(&[
            "split",
            "tsconfig.json",
            "--at",
            "compilerOptions",
            "-o",
            "parts",
            "--json",
        ])
        .expect(
            0,
            "",
            &[
                "created parts/target.json\ncreated parts/module.json\ncreated parts/strict.json\n",
                "the way back: confq combine parts --into tsconfig.json --at compilerOptions --json\n",
            ],
        );
    assert_eq!(place.read("parts/target.json"), "\"es5\" // old browsers\n");
    assert_eq!(
        place.read("parts/module.json"),
        "/* Modules,\n   all of them */\n\"commonjs\"\n"
    );
    let with_flags = |command: &[&str]| place.run(&[command, &["--at", "compilerOptions", "--json"]].concat());
    let check = || with_flags(&["check", "tsconfig.json", "parts"]);
    let combine = |flags: &[&str]| with_flags(&[&["combine", "parts", "--into", "tsconfig.json"], flags].concat());
    check().expect(0, "", &["tsconfig.json fits, 3 parts checked"]);
    combine(&[]).expect(0, "", &["tsconfig.json stays as it is, nothing is different"]);
    assert_eq!(place.read("tsconfig.json"), SETTINGS);

    place.write("parts/target.json", "\"es2022\" // new ones\n");
    place.write("parts/lib.json", "// the page\n[\n  \"dom\"\n]\n");
    place.write("parts/old.yml", "a: 1\n");
    check().expect(
        1,
        "parts/target.json: ~ the whole document: es5 -> es2022\nparts/lib.json: the file has no entry in tsconfig.json\n",
        &[
            "note: files that are not JSON have no place in tsconfig.json and are left out: old.yml",
            "confq combine parts --into tsconfig.json --at compilerOptions --json puts the parts into tsconfig.json",
            "confq split tsconfig.json -o parts --force --at compilerOptions --json writes the parts again",
        ],
    );
    let shown = combine(&["--dry-run"]);
    shown.says(0, &["replaced: compilerOptions.target (line 5) with parts/target.json"]);
    assert!(shown.output.contains("+    // the page\n"), "{}", shown.output);
    combine(&[]).expect(0, "", &["new: compilerOptions.lib from parts/lib.json"]);
    let expected = SETTINGS
        .replace("\"es5\", // old browsers", "\"es2022\", // new ones")
        .replace(
            "\"strict\": true\n",
            "\"strict\": true,\n    // the page\n    \"lib\": [\n      \"dom\"\n    ]\n",
        );
    assert_eq!(place.read("tsconfig.json"), expected);
    check().says(0, &["4 parts checked"]);
    combine(&[]).says(0, &["stays as it is"]);

    std::fs::remove_file(place.path("parts/module.json")).unwrap();
    combine(&[]).expect(
        2,
        "",
        &[
            "the part module.json is missing",
            "--json --delete --dry-run shows what would go",
        ],
    );
    combine(&["--delete"]).says(0, &["removed: compilerOptions.module"]);
    let gone = "    /* Modules,\n       all of them */\n    \"module\": \"commonjs\",\n";
    assert_eq!(place.read("tsconfig.json"), expected.replace(gone, ""));
}

#[test]
fn the_plan_of_a_split_can_be_read_by_programs() {
    let place = Workplace::new(&[
        ("tsconfig.json", SETTINGS),
        ("p/include.json", "[1]\n"),
        ("p/old.json", "1\n"),
    ]);
    let split = |flags: &[&str]| place.run(&[&["split", "tsconfig.json", "-o", "p", "--json"], flags].concat());
    split(&["--dry-run", "--force"]).expect(
        0,
        "create     p/compilerOptions.json\noverwrite  p/include.json\n",
        &[
            "no part has the comment \"// for everybody\", because it is outside of the brackets",
            "p/old.json has no entry in tsconfig.json",
        ],
    );
    let found = split(&["--dry-run", "--force", "--format", "json"]);
    let last = "      \"file\": \"p/include.json\",\n      \"action\": \"overwrite\",\n      \"document\": 1,\n      \
                \"path\": \"include\",\n      \"line\": 11\n    }\n  ]\n}\n";
    assert!(found.output.ends_with(last), "{}", found.output);
    split(&["--only", "include", "--force"]).expect(0, "[\"src/**/*\"]\n", &["changed p/include.json"]);
    let print = |flags: &[&str]| place.run(&[&["split", "tsconfig.json", "--json", "--stdout"], flags].concat());
    print(&["--only", "include.json"]).expect(0, "[\"src/**/*\"]\n", &[]);
    print(&[]).expect(2, "", &["only one can be printed", "name it with --only"]);
}

#[test]
fn without_the_flag_everything_is_as_before() {
    let plain = "{\n  \"a\": 1,\n  \"b\": {\"c\": \"x\"}\n}\n";
    let place = Workplace::new(&[("a.json", plain), ("tsconfig.json", SETTINGS)]);
    place
        .run(&["split", "a.json", "-o", "yaml"])
        .expect(0, "", &["the way back: confq combine yaml --into a.json\n"]);
    assert_eq!(place.read("yaml/b.yml"), "{\"c\": \"x\"}\n");
    place
        .run(&["check", "a.json", "yaml"])
        .expect(0, "", &["a.json fits, 2 parts checked"]);
    let message = "this is JSON with comments, and its parts would be YAML files that cannot hold them";
    for (call, tip) in [
        (vec!["split", "tsconfig.json"], "confq split tsconfig.json --json"),
        (
            vec!["check", "tsconfig.json", "yaml"],
            "confq check tsconfig.json yaml --json",
        ),
        (
            vec!["combine", "yaml", "--into", "tsconfig.json"],
            "confq combine yaml --into tsconfig.json --json",
        ),
    ] {
        let tip = format!("tip: {tip} works with .json files");
        place.run(&call).expect(2, "", &[message, &tip]);
    }
    // the flag was forgotten
    place.run(&["split", "a.json", "-o", "json", "--json"]).says(0, &[]);
    place.run(&["check", "a.json", "json"]).says(
        1,
        &[
            "2 of 2 parts are missing",
            "tip: confq check a.json json --json works with .json files",
        ],
    );
    place.run(&["combine", "json", "--into", "a.json"]).expect(
        2,
        "",
        &[
            "json has none of the parts",
            "tip: confq combine json --into a.json --json works with .json files",
        ],
    );
    place.run(&["combine", "json", "-o", "a.json"]).expect(
        2,
        "",
        &["tip: confq combine json --into a.json --json puts the parts back into it"],
    );
    assert_eq!(place.read("a.json"), plain);
}

#[test]
fn only_json_has_json_parts() {
    let place = Workplace::new(&[
        ("a.yml", "{\"a\": 1}\n"),
        ("b.json", "a: secret\n"),
        ("c.json", "{\"\": 1, \"x/\": 2}\n"),
        ("d.json", "{\"a\": 1}\n"),
    ]);
    for (call, messages) in [
        (
            vec!["split", "a.yml", "--json"],
            vec!["only a JSON file has .json files as parts", "leave out --json"],
        ),
        (
            vec!["check", "a.yml", "--json"],
            vec!["only a JSON file has .json files as parts"],
        ),
        (
            vec!["combine", ".", "--into", "a.yml", "--json"],
            vec!["only a JSON file has .json files as parts"],
        ),
        (
            vec!["split", "b.json", "--json"],
            vec![
                "b.json:1: this is not valid JSON: a map needs braces",
                "leave out --json",
            ],
        ),
        (
            vec!["split", "c.json", "--json"],
            vec!["the key \"\" gives no usable file name", "--name '{index}.json'"],
        ),
        (
            vec!["split", "d.json", "--json", "--name", "{key}.yml"],
            vec!["has no ending such as .json"],
        ),
        (
            vec!["split", "d.json", "--json", "--by", "document"],
            vec!["cannot be split by document"],
        ),
        (
            vec!["combine", "a.yml", "-o", "x", "--json"],
            vec!["--json needs --into"],
        ),
    ] {
        let ran = place.run(&call);
        ran.expect(2, "", &messages);
        assert!(!ran.messages.contains("secret"), "{}", ran.messages);
    }
    assert_eq!(place.names(), ["a.yml", "b.json", "c.json", "d.json"]);
    place
        .run(&["split", "c.json", "--json", "--name", "{index}.json", "-o", "c"])
        .says(
            0,
            &["the way back: confq combine c --into c.json --name '{index}.json' --json"],
        );
    assert_eq!(place.read("c/2.json"), "2\n");
    // no name says what standard input is
    let input = "{\"items\": [{\"name\": \"a\"}]}";
    let call = [
        "split",
        "-",
        "--at",
        "items",
        "--name",
        "{name}.json",
        "--json",
        "-o",
        "in",
    ];
    place.run_with(input, &call).expect(0, "", &["created in/a.json"]);
    place
        .run_with("{\"items\": [1 2]}", &call)
        .expect(2, "", &["standard input:1: this is not valid JSON"]);
}

#[test]
fn a_mistake_in_a_part_is_explained() {
    let text = "{\"a\": {\"b\": 1}}\n";
    let place = Workplace::new(&[("a.json", text)]);
    for (part, message) in [
        (
            "{\n  \"b\": 1\n  \"password\": \"secret\"\n}\n",
            "parts/a.json:3: a comma is missing before this",
        ),
        (
            "{b: 'secret'}\n",
            "parts/a.json:1: this is not valid JSON: only JSON5 allows single quotes",
        ),
        (
            "b: secret\n",
            "parts/a.json:1: this is not valid JSON: a map needs braces",
        ),
        (
            "// secret\n",
            "parts/a.json:1: this is not valid JSON: there is no value in the file",
        ),
    ] {
        place.write("parts/a.json", part);
        for call in [
            vec!["check", "a.json", "parts", "--json"],
            vec!["combine", "parts", "--into", "a.json", "--json"],
        ] {
            let ran = place.run(&call);
            ran.expect(2, "", &[message]);
            assert!(
                part.starts_with("{\n") || !ran.messages.contains("secret"),
                "{}",
                ran.messages
            );
        }
        assert_eq!(place.read("a.json"), text);
    }
}

#[test]
fn a_part_that_is_one_word_can_be_changed_like_a_file() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS)]);
    let flags = ["--at", "compilerOptions", "--json"];
    place.run(&[&["split", "tsconfig.json", "-o", "parts"], &flags[..]].concat());
    place
        .run(&["lint", "parts/target.json", "parts/strict.json"])
        .says(0, &["no findings in 2 files"]);
    place.run(&["set", "parts/target.json", "", "es2022"]).says(0, &[]);
    assert_eq!(place.read("parts/target.json"), "\"es2022\" // old browsers\n");
    place
        .run(&[&["combine", "parts", "--into", "tsconfig.json"], &flags[..]].concat())
        .says(0, &["1 line changed"]);
    assert_eq!(place.read("tsconfig.json"), SETTINGS.replace("es5", "es2022"));
}
