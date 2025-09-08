//! The commands that also know TOML.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const ONE: &str = "[package]\nname = \"one\"\nversion = \"1.0.0\" # with two\n\n[dependencies]\nserde = \"1\"\n";
const TWO: &str = "[package]\nname = \"two\"\nversion = '1.0.0'\n\n[[bin]]\nname = \"a\"\n\n[[bin]]\nname = \"b\"\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("one/Cargo.toml", ONE),
        ("two/Cargo.toml", TWO),
        ("two/a.yml", "a: 1\n"),
        ("broken.toml", "a = 1\na = 2\n"),
    ])
}

#[test]
fn values_are_read_with_the_same_paths() {
    let place = place();
    for (arguments, expected) in [
        (vec!["get", "one/Cargo.toml", "package.version"], "1.0.0\n"),
        (vec!["get", "one/Cargo.toml:6"], "1\n"),
        (vec!["get", "two/Cargo.toml", "bin[*].name"], "a\nb\n"),
        (vec!["get", "two/Cargo.toml", "bin[name=b]"], "name = \"b\"\n"),
        (vec!["get", "*/Cargo.toml", "package.name"], "one\ntwo\n"),
        (
            vec!["paths", "two/Cargo.toml", "bin"],
            "bin[0].name\ta\nbin[1].name\tb\n",
        ),
    ] {
        place.run(&arguments).expect(0, expected, &[]);
    }
}

#[test]
fn only_the_asked_values_change_also_in_many_files() {
    let place = place();
    let arguments = ["set", "*/Cargo.toml", "package.version", "1.1.0"];
    place.run(&arguments).says(0, &["changed"]);
    assert_eq!(place.read("one/Cargo.toml"), ONE.replace("1.0.0", "1.1.0"));
    assert_eq!(place.read("two/Cargo.toml"), TWO.replace("1.0.0", "1.1.0"));
    place.run(&["delete", "two/Cargo.toml", "bin[0]"]).says(0, &[]);
    let expected = "[package]\nname = \"two\"\nversion = '1.1.0'\n\n[[bin]]\nname = \"b\"\n";
    assert_eq!(place.read("two/Cargo.toml"), expected);
}

#[test]
fn a_folder_still_means_only_yaml() {
    let place = place();
    place.run(&["lint", "."]).expect(0, "", &["1 file"]);
    place.run(&["paths", "two"]).expect(0, "two/a.yml:1\ta\t1\n", &[]);
}

#[test]
fn a_broken_file_is_explained_and_stays() {
    let place = place();
    let message = ["broken.toml: this is not valid TOML: line 2, column 1: \"a\" is already there"];
    place.run(&["set", "broken.toml", "a", "3"]).says(2, &message);
    assert_eq!(place.read("broken.toml"), "a = 1\na = 2\n");
    let table = place.run(&["set", "one/Cargo.toml", "package", "3"]);
    table.says(
        2,
        &[
            "package is a map with 2 keys",
            "tip: name a key in it, or delete it first",
        ],
    );
    let finding = "broken.toml:2:1: This is not valid TOML: \"a\" is already there with another value. Give it another name or \
                   remove one of the two. (duplicate-key)\n";
    place.run(&["lint", "broken.toml"]).expect(1, finding, &[]);
}

#[test]
fn a_yaml_text_with_this_name_is_yaml_as_before() {
    let place = Workplace::new(&[("a.toml", "a: no # x\nb:\n  c: 2\n"), ("b.toml", "a: no\nb:\n  c: 3\n")]);
    place.run(&["get", "a.toml", "b.c"]).expect(0, "2\n", &[]);
    place.run(&["lint", "a.toml"]).says(1, &[]);
    place.run(&["split", "a.toml", "-o", "parts"]).says(0, &[]);
    place.run(&["check", "a.toml", "parts"]).says(0, &[]);
    place.run(&["diff", "a.toml", "b.toml"]).says(1, &[]);
    place.run(&["a.toml"]).expect(0, "a\tno\nb.c\t2\n", &[]);
    place.run(&["set", "*.toml", "b.c", "4"]).says(0, &[]);
    assert_eq!(place.read("a.toml"), "a: no # x\nb:\n  c: 4\n");
}

#[test]
fn the_line_of_the_first_item_never_deletes_the_whole_list() {
    let place = place();
    place.run(&["delete", "two/Cargo.toml:5"]).says(0, &[]);
    let expected = "[package]\nname = \"two\"\nversion = '1.0.0'\n\n[[bin]]\nname = \"b\"\n";
    assert_eq!(place.read("two/Cargo.toml"), expected);
}

#[test]
fn a_typo_gets_the_right_key() {
    let place = place();
    let typo = ["set", "*/Cargo.toml", "package.versoin", "2", "--where", "package.name"];
    place
        .run(&typo)
        .says(2, &["did you mean ymlio set '*/Cargo.toml' package.version 2"]);
    let one = ["set", "one/Cargo.toml", "package.versoin", "2"];
    place
        .run(&one)
        .says(2, &["did you mean ymlio set one/Cargo.toml package.version 2"]);
    let from_yq = ["get", "one/Cargo.toml", ".package.version"];
    place
        .run(&from_yq)
        .says(2, &["did you mean ymlio get one/Cargo.toml package.version"]);
}

#[test]
fn other_commands_do_not_touch_toml() {
    let place = place();
    for command in [
        vec!["split", "one/Cargo.toml"],
        vec!["check", "one/Cargo.toml", "one"],
        vec!["edit", "one/Cargo.toml", "package"],
        vec!["patch", "one/Cargo.toml", "two/a.yml"],
        vec!["why", "one/Cargo.toml", "package.name"],
        vec!["log", "one/Cargo.toml"],
        vec!["diff", "one/Cargo.toml", "two/Cargo.toml"],
        vec!["merge", "one/Cargo.toml", "one/Cargo.toml", "two/Cargo.toml"],
    ] {
        let message = "Cargo.toml: this is TOML, and only get, paths, set, delete and lint can read it";
        place.run(&command).says(2, &[message]);
    }
    let json = ["get", "one/Cargo.toml", "package", "--format", "json"];
    place.run(&json).says(2, &["TOML cannot be shown as JSON yet"]);
    assert_eq!(place.read("one/Cargo.toml"), ONE);
}
