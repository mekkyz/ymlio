//! JSON files: the name decides how they are read, and every command knows their comments.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const SETTINGS: &str = "{\n  // the target\n  \"compilerOptions\": {\n    \"target\": \"es5\", // old browsers\n    \
                        \"strict\": true,\n  },\n}\n";

#[test]
fn comments_in_json_are_no_keys() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS)]);
    place
        .run(&["lint", "tsconfig.json"])
        .says(0, &["no findings in 1 file"]);
    place.run(&["paths", "tsconfig.json"]).expect(
        0,
        "compilerOptions.target\tes5\ncompilerOptions.strict\ttrue\n",
        &[],
    );
    place.run(&["get", "tsconfig.json", "compilerOptions"]).expect(
        0,
        "{\n  \"target\": \"es5\", // old browsers\n  \"strict\": true,\n}\n",
        &[],
    );
    place
        .run(&["set", "tsconfig.json", "compilerOptions.target", "es2022"])
        .expect(
            0,
            "",
            &["changed tsconfig.json (1 line changed, 6 stay exactly as they are)"],
        );
    assert_eq!(place.read("tsconfig.json"), SETTINGS.replace("es5", "es2022"));
    place.run(&["set", "tsconfig.json", "compilerOptions.lib[+]", "dom", "--create"]);
    place.run(&["delete", "tsconfig.json", "compilerOptions.target"]);
    assert_eq!(
        place.read("tsconfig.json"),
        "{\n  // the target\n  \"compilerOptions\": {\n    \"strict\": true,\n    \"lib\": [\"dom\"],\n  },\n}\n"
    );
}

#[test]
fn an_editor_gets_a_part_with_its_comments() {
    let mut place = Workplace::new(&[("a.jsonc", SETTINGS)]);
    place.set("VISUAL", "sed -i.bak -e 's/old/new/' -e 's/es5/es6/'");
    if cfg!(unix) {
        place
            .run(&["edit", "a.jsonc", "compilerOptions"])
            .says(0, &["1 line changed"]);
        assert_eq!(
            place.read("a.jsonc"),
            SETTINGS.replace("old", "new").replace("es5", "es6")
        );
    }
}

#[test]
fn standard_input_and_other_names_are_json_if_nothing_else_makes_sense() {
    let place = Workplace::new(&[
        (".babelrc", "{ // c\n \"a\": 1\n}\n"),
        ("a.yml", "[\"a\", // b\n\"c\"]\n"),
    ]);
    place.run(&["get", ".babelrc", "a"]).expect(0, "1\n", &[]);
    place.run(&["get", "a.yml", "[1]"]).expect(0, "// b \"c\"\n", &[]);
    let text = "/* c */ {\"a\": 1}\n";
    place
        .run_with(text, &["set", "-", "a", "2"])
        .expect(0, "/* c */ {\"a\": 2}\n", &[]);
}

#[test]
fn the_first_key_of_an_empty_file_is_json() {
    let place = Workplace::new(&[("a.json", "{}\n"), ("a.yml", "{}\n")]);
    place.run(&["set", "a.json", "a", "b"]).says(0, &[]);
    place.run(&["set", "a.yml", "a", "b"]).says(0, &[]);
    assert_eq!(
        (place.read("a.json"), place.read("a.yml")),
        ("{\"a\": \"b\"}\n".into(), "a: b\n".into())
    );
}

#[test]
fn json_with_comments_is_not_taken_apart() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS), ("a.json", "{\"a\": {\"b\": 1}}\n")]);
    for command in ["split", "check"] {
        place
            .run(&[command, "tsconfig.json"])
            .expect(2, "", &["this is JSON with comments"]);
    }
    assert_eq!(place.names(), ["a.json", "tsconfig.json"]);
    place.run(&["split", "a.json", "-o", "parts"]).says(0, &[]);
    assert_eq!(place.read("parts/a.yml"), "{\"b\": 1}\n");
}

/// Before, this took minutes.
#[test]
fn many_places_in_a_long_json_file_change_fast() {
    let entry =
        |number: usize| format!("\"p{number}\": {{\"version\": \"1.0\", \"files\": [{number}, 2, 3, 4, 5, 6]}}");
    let entries: Vec<String> = (0..3000).map(entry).collect();
    let on_one_line = format!("{{{}}}", entries.join(", "));
    let on_many_lines = format!("{{\n{}\n}}\n", entries.join(",\n"));
    let place = Workplace::new(&[("one.json", &on_one_line), ("many.json", &on_many_lines)]);
    let start = std::time::Instant::now();
    let ran = place.run(&["paths", "one.json"]);
    assert_eq!((ran.code, ran.output.lines().count()), (0, 21_000));
    place
        .run(&["set", "many.json", "[*].version", "2.0"])
        .says(0, &["3000 lines changed"]);
    assert_eq!(place.read("many.json"), on_many_lines.replace("1.0", "2.0"));
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
