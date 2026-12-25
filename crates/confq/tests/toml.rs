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
        .says(2, &["did you mean confq set '*/Cargo.toml' package.version 2"]);
    let one = ["set", "one/Cargo.toml", "package.versoin", "2"];
    place
        .run(&one)
        .says(2, &["did you mean confq set one/Cargo.toml package.version 2"]);
    let from_yq = ["get", "one/Cargo.toml", ".package.version"];
    place
        .run(&from_yq)
        .says(2, &["did you mean confq get one/Cargo.toml package.version"]);
}

#[test]
fn other_commands_do_not_touch_toml() {
    let place = place();
    place.write(
        "later/Cargo.toml",
        "[package]\n{% if x %}\nname = \"{{ x }}\"\n{% endif %}\n",
    );
    for command in [
        vec!["split", "one/Cargo.toml"],
        vec!["check", "one/Cargo.toml", "one"],
        vec!["edit", "one/Cargo.toml", "package"],
        vec!["patch", "one/Cargo.toml", "two/a.yml"],
        vec!["why", "one/Cargo.toml", "package.name"],
        vec!["merge", "one/Cargo.toml"],
        vec!["move", "one/Cargo.toml", "package.name", "dependencies.name"],
        vec!["move", "*/Cargo.toml", "package.name", "dependencies.name"],
        vec!["split", "one/Cargo.toml", "--json"],
        vec!["validate", "one/Cargo.toml"],
        vec!["validate", "later/Cargo.toml"],
        vec!["validate", "--schema", "one/Cargo.toml", "two/a.yml"],
        vec!["combine", "--into", "one/Cargo.toml", "one"],
    ] {
        let message =
            "Cargo.toml: this is TOML, and only get, paths, set, delete, rename, sort, lint, diff and log can read it";
        place.run(&command).says(2, &[message]);
    }
    assert_eq!(place.read("one/Cargo.toml"), ONE);
}

#[test]
fn three_toml_files_are_merged_by_their_lines_as_before() {
    let base = "[a]\nx = 1\ny = 1\nz = 1\n";
    let [ours, theirs] = [base.replace("x = 1", "x = 2"), base.replace("z = 1", "z = 2")];
    let other = base.replace("x = 1", "x = 3");
    let files = [
        ("base.toml", base),
        ("ours.toml", ours.as_str()),
        ("theirs.toml", theirs.as_str()),
        ("other.toml", other.as_str()),
    ];
    let place = Workplace::new(&files);
    let ran = place.run(&["merge", "base.toml", "ours.toml", "theirs.toml"]);
    ran.says(
        0,
        &["git joined the lines, and confq could not check them: merge only knows YAML and JSON so far\n"],
    );
    assert_eq!(ran.output, "[a]\nx = 2\ny = 1\nz = 2\n");
    let ran = place.run(&["merge", "base.toml", "ours.toml", "other.toml"]);
    ran.says(1, &["a conflict is left: merge only knows YAML and JSON so far\n"]);
    assert!(ran.output.contains("<<<<<<<"), "{}", ran.output);
    for (word, tip) in [("insert", "confq set base.toml"), ("view", "confq paths base.toml")] {
        place
            .run(&[word, "base.toml"])
            .says(2, &[&format!("did you mean {tip}\n")]);
    }
}

#[test]
fn values_can_be_json() {
    let text =
        "a = 0xF_F\nb = 1_0.50\nc = -inf\nd = 2026-01-02\ne = true\n\"<<\" = { x = 'y' }\n\n[[f]]\ng = [1, \"2\"]\n";
    let place = Workplace::new(&[("a.toml", text)]);
    let ran = place.run(&["get", "a.toml", "", "--format", "json"]);
    let data = "\"type\": \"map\", \"value\": null, \"data\": {\"a\": 255, \"b\": 10.50, \"c\": \"-inf\", \"d\": \"2026-01-02\", \
                \"e\": true, \"<<\": {\"x\": \"y\"}, \"f\": [{\"g\": [1, \"2\"]}]}";
    assert!(ran.code == 0 && ran.output.contains(data), "{}", ran.output);
    let ran = place.run(&["paths", "a.toml", "--format", "json"]);
    for (path, line, name, value, data) in [
        ("a", 1, "int", "0xF_F", "255"),
        ("b", 2, "float", "1_0.50", "10.50"),
        ("d", 4, "timestamp", "2026-01-02", "\"2026-01-02\""),
        ("e", 5, "bool", "true", "true"),
        ("f[0].g[1]", 9, "str", "2", "\"2\""),
    ] {
        let entry = format!(
            "\"path\": \"{path}\", \"line\": {line}, \"type\": \"{name}\", \"value\": \"{value}\", \"data\": {data}}}"
        );
        assert!(ran.output.contains(&entry), "{entry} in {}", ran.output);
    }
}

#[test]
fn a_path_can_be_copied_from_the_file() {
    let text = "[target.'cfg(unix)'.dependencies]\nnix = \"0.27\"\n";
    let place = Workplace::new(&[("a.toml", text), ("b.toml", text), ("a.yml", "\"'a'\": 1\na: 2\n")]);
    let path = "target.'cfg(unix)'.dependencies";
    place
        .run(&["get", "a.toml", &format!("{path}.nix")])
        .expect(0, "0.27\n", &[]);
    let set = ["set", "*.toml", &format!("{path}.nix"), "0.29", "--where", path];
    place.run(&set).says(0, &["changed"]);
    assert_eq!(place.read("b.toml"), text.replace("0.27", "0.29"));
    // in YAML, a ' stays a part of the key, as in 1.0
    place.run(&["get", "a.yml", "'a'"]).expect(0, "1\n", &[]);
}

#[test]
fn a_new_entry_that_does_not_fit_gets_the_way_on() {
    let place = place();
    let workspace = ["set", "one/Cargo.toml", "dependencies.serde.workspace", "true"];
    place.run(&workspace).says(
        2,
        &[
            "dependencies.serde.workspace: this is a single value, not a map (line 6)",
            "tip: put a table in its place: confq set one/Cargo.toml dependencies.serde '{ workspace = ... }'",
        ],
    );
    let list = ["set", "one/Cargo.toml", "package.name.x", "1"];
    place.run(&list).says(
        2,
        &["put a table in its place: confq set one/Cargo.toml package.name '{ x = ... }'"],
    );
    let all = ["set", "*/Cargo.toml", "package.license", "MIT"];
    place.run(&all).says(
        2,
        &[
            "none of the 2 files has package.license",
            "tip: confq set '*/Cargo.toml' package.license MIT --create --where package adds it to every file with package",
        ],
    );
    place.run(&[&all[..], &["--create"]].concat()).says(
        2,
        &["such as confq set '*/Cargo.toml' package.license MIT --create --where package"],
    );
    place
        .run(&[&all[..], &["--create", "--where", "package"]].concat())
        .says(0, &["2 values in 2 files changed"]);
    assert_eq!(
        place.read("one/Cargo.toml"),
        ONE.replace("two\n", "two\nlicense = \"MIT\"\n")
    );
}

#[test]
fn a_folder_with_toml_alone_names_the_pattern() {
    let place = Workplace::new(&[("one/Cargo.toml", ONE), ("one/readme.txt", "x")]);
    let message = "there are no .yml or .yaml files in one";
    let tip = "tip: a folder means its YAML files, so name TOML with a pattern: 'one/**/Cargo.toml'";
    for arguments in [
        vec!["get", "one", "[**].name"],
        vec!["set", "one", "[**].name", "b"],
        vec!["delete", "one", "[**].name"],
    ] {
        place.run(&arguments).says(2, &[message, tip]);
    }
    let ran = place.run(&["get", "one/**/Cargo.toml", "[**].name"]);
    ran.expect(0, "one\n", &[]);
}

#[test]
fn two_files_are_compared_by_meaning() {
    let old = "[package]\nname = \"one\"\nsince = 2026-01-02T10:00:00Z\n\n[dependencies]\nserde = \"1\"\n";
    let new = "[dependencies]\nrand = { version = \"0.9\", features = [\"std\"] }\n# a text\nserde = '1.0'\n\n\
               [package]\nsince = 2026-01-02 10:00:00Z\nname = \"one\"\n";
    let place = Workplace::new(&[("a.toml", old), ("b.toml", new), ("c.yml", "package: {name: one}\n")]);
    let expected = "~ dependencies.serde: \"1\" -> \"1.0\"\n\
                    + dependencies.rand: { version = \"0.9\", features = [\"std\"] }\n";
    place.run(&["diff", "a.toml", "b.toml"]).expect(1, expected, &[]);
    let json = place.run(&["diff", "a.toml", "b.toml", "--format", "json"]);
    let change = "{\"change\": \"changed\", \"path\": \"dependencies.serde\", \"old\": \"\\\"1\\\"\", \"old_line\": 6, \
                  \"new\": \"\\\"1.0\\\"\", \"new_line\": 4}";
    assert!(json.code == 1 && json.output.contains(change), "{}", json.output);
    // a pipe has no name, so it is read like the other file
    place.run_with(old, &["diff", "-", "b.toml"]).expect(1, expected, &[]);
    place.run(&["diff", "c.yml", "a.toml"]).expect(
        1,
        "+ package.since: 2026-01-02T10:00:00Z\n+ dependencies: { serde = \"1\" }\n",
        &[],
    );
    place.write("b.toml", "a = 1\na = 2\n");
    let message = "b.toml: this is not valid TOML: line 2, column 1: \"a\" is already there";
    place.run(&["diff", "a.toml", "b.toml"]).says(2, &[message]);
}

#[test]
fn the_flags_of_version_1_3_work_or_say_why_not() {
    let text = ONE.replace("\n\n[dep", "\nimage = 'ghcr.io/shop/web:2.0' # it\n\n[dep");
    let place = Workplace::new(&[("one/Cargo.toml", &text), ("broken.toml", "a = [\n")]);
    let file = "one/Cargo.toml";
    let tag = ["set", "*/Cargo.toml", "[**].image", "ghcr.io/shop/*:2.1", "--tag"];
    place.run(&tag).says(0, &["1 value in 1 file changed"]);
    assert_eq!(place.read(file), text.replace("2.0'", "2.1'"));
    let outline = "package\t{3 keys}\ndependencies\t{1 key}\n";
    place.run(&["paths", file, "--depth", "1"]).expect(0, outline, &[]);
    place
        .run(&["get", file, "package.name", "--document", "1"])
        .expect(0, "one\n", &[]);
    place.run(&["delete", file, "--document", "1", "--whole"]).says(
        2,
        &["one/Cargo.toml: a TOML file has only one document, and that is the whole file"],
    );
    let repair = place.run(&["lint", "broken.toml", "--repair"]);
    repair.says(1, &["broken.toml: no repair is known, nothing was written"]);
    assert_eq!(place.read("broken.toml"), "a = [\n");
}

/// Below a comment, `[server` looks like the start of a list in YAML.
#[test]
fn a_broken_toml_file_is_never_repaired_as_yaml() {
    for text in [
        "# x\n[server\nport = 80\n",
        "\n[server\nport = 80\n",
        "# x\na = [1, 2\n",
        "# x\nname\n",
    ] {
        let place = Workplace::new(&[("x.toml", text)]);
        let repair = place.run(&["lint", "x.toml", "--repair"]);
        repair.says(1, &["x.toml: no repair is known, nothing was written"]);
        assert_eq!(place.read("x.toml"), text);
        let plain = place.run(&["lint", "x.toml"]);
        assert!(!plain.output.contains("repair:") && !plain.messages.contains("repair:"));
    }
}

#[test]
fn a_package_has_the_same_path_in_every_form() {
    let python = "[project]\ndependencies = [\"click>=8\", \"rich\"]\n";
    let cargo = "[dependencies]\nclap = { version = \"4\", features = [\"derive\"] }\nlog = \"0.4\"\n";
    let place = Workplace::new(&[("pyproject.toml", python), ("Cargo.toml", cargo)]);
    let path = "project.dependencies[name=click]";
    place
        .run(&["set", "pyproject.toml", path, "click>=8.2"])
        .says(0, &["1 line changed"]);
    assert_eq!(place.read("pyproject.toml"), python.replace("=8", "=8.2"));
    place
        .run(&["get", "pyproject.toml", "project.dependencies.click"])
        .says(
            2,
            &["tip: did you mean confq get pyproject.toml 'project.dependencies[name=click]'"],
        );
    place.run(&["set", "Cargo.toml", "dependencies.clap", "5"]).says(
        2,
        &["tip: confq set Cargo.toml dependencies.clap.version 5 changes only its version"],
    );
    place
        .run(&["set", "Cargo.toml", "dependencies.log.features[+]", "std", "--create"])
        .says(0, &["dependencies.log was a text and is a table with this version now"]);
    let table = "log = { version = \"0.4\", features = [\"std\"] }";
    assert_eq!(place.read("Cargo.toml"), cargo.replace("log = \"0.4\"", table));
}

#[test]
fn a_new_text_keeps_the_name_of_its_package() {
    let python = "[project]\ndependencies = [\n  \"rich\",\n  \"click[x]>=8 ; python_version < '3.9'\",\n]\n";
    let place = Workplace::new(&[("pyproject.toml", python), ("b/pyproject.toml", python)]);
    let path = "project.dependencies[name=click]";
    let stops = |words: &[&str], tip: &str| {
        let ran = place.run(&[&["set"], words].concat());
        let message = "project.dependencies[1] is about click, and the new text does not start with this name (line 4)";
        ran.expect(2, "", &[message, &format!("tip: {tip}")]);
        assert_eq!(place.read("pyproject.toml"), python);
        assert_eq!(place.read("b/pyproject.toml"), python);
    };
    let file = "pyproject.toml";
    let whole = "\"click[x]>=9 ; python_version < '3.9'\"";
    let meant = format!("did you mean confq set pyproject.toml '{path}' {whole}");
    stops(&[file, path, ">=9"], &meant);
    stops(&[file, path, "9"], &meant);
    stops(&[file, path, ">=9", "--text"], &format!("{meant} --text"));
    stops(
        &[file, path, "\">=9\"", "--yaml"],
        "did you mean confq set pyproject.toml",
    );
    stops(&["**/pyproject.toml", path, ">=9"], "did you mean confq set");
    stops(&[file, "project[*][name=click]", ">=9"], "did you mean confq set");
    stops(
        &[file, path, "flask>=3"],
        "confq set pyproject.toml 'project.dependencies[1]' 'flask>=3' puts another package in its place",
    );
    stops(&[file, path, "=9"], "write the whole text, such as 'click>=2.0'");
    // the tip works as it is
    let fixed = "click[x]>=9 ; python_version < '3.9'";
    place.run(&["set", file, path, fixed]).says(0, &["1 line changed"]);
    assert_eq!(place.read(file), python.replace("=8", "=9"));
    // a number means the item, whatever is there
    place.run(&["set", file, "project.dependencies[1]", ">=9"]).says(0, &[]);
    assert_eq!(
        place.read(file),
        "[project]\ndependencies = [\n  \"rich\",\n  \">=9\",\n]\n"
    );
}

#[test]
fn a_second_item_for_a_package_gets_a_note() {
    let python = "[project]\ndependencies = [\n  \"rich\",\n  \"Click[x]>=8\",\n]\nkeywords = [\"click\"]\n";
    let place = Workplace::new(&[("pyproject.toml", python)]);
    let (file, new) = ("pyproject.toml", "project.dependencies[+]");
    let note = "note: pyproject.toml: line 4: project.dependencies has Click already, \
                confq set pyproject.toml 'project.dependencies[1]' 'click[x]>=9' changes that one";
    let trial = place.run(&["set", file, new, "click>=9", "-n"]);
    trial.says(0, &[note]);
    assert!(!trial.messages.contains("confq delete"), "{}", trial.messages);
    let undo = "confq delete pyproject.toml 'project.dependencies[2]' removes the new one";
    let written = python.replace("x]>=8\",\n", "x]>=8\",\n  \"click>=9\",\n");
    for more in [&[][..], &["--format", "json"]] {
        place.write(file, python);
        let ran = place.run(&[&["set", file, new, "click>=9"], more].concat());
        ran.says(0, &[&format!("{note}, and {undo}")]);
        assert_eq!(place.read(file), written);
    }
    place.write(file, python);
    // keywords is no list of packages
    let ran = place.run(&["set", file, "project[*][+]", "click>=9"]);
    assert_eq!(
        (ran.code, ran.messages.matches("already").count()),
        (0, 1),
        "{}",
        ran.messages
    );
    // both commands work as they are
    place.write(file, &written);
    place
        .run(&["set", file, "project.dependencies[1]", "click[x]>=9"])
        .says(0, &[]);
    place.run(&["delete", file, "project.dependencies[2]"]).says(0, &[]);
    assert_eq!(place.read(file), python.replace("Click[x]>=8", "click[x]>=9"));
    // a later step moves the numbers, and two new ones are meant
    place.write(file, "[project]\ndependencies = [\"click>=8\", \"rich\"]\n");
    let moved = "confq set pyproject.toml 'project.dependencies[1]' 'click>=9' changes that one, \
                 and confq delete pyproject.toml 'project.dependencies[2]' removes";
    place
        .run(&["set", file, new, "click>=9", new, "attrs"])
        .says(0, &[moved]);
    let both = [
        "set",
        file,
        new,
        "httpx>=1 ; os_name == 'nt'",
        new,
        "httpx>=2 ; os_name != 'nt'",
    ];
    let ran = place.run(&both);
    assert!(ran.code == 0 && !ran.messages.contains("already"), "{}", ran.messages);
}

#[test]
fn one_version_for_many_packages_leaves_their_signs() {
    let cargo = "[workspace.dependencies]\na = { version = \"=1.1.0\", path = \"a\" }\nb = { version = \"1.1.0\", path = \"b\" }\n\
                 log = { version = \"0.4\" }\n\n[workspace.dependencies.c]\nversion = '~1.1.0'\npath = \"c\"\n";
    let place = Workplace::new(&[("Cargo.toml", cargo)]);
    let set = |more: &[&str], version: &str| {
        let words = ["set", "Cargo.toml", "workspace.dependencies[*].version", version];
        place.run(&[words.as_slice(), &["--where", "workspace.dependencies[*].path"], more].concat())
    };
    let note = "note: Cargo.toml: 2 versions keep the sign in front, as at workspace.dependencies.a.version";
    set(&[], "1.2.0").says(0, &[note, "3 lines changed"]);
    assert_eq!(place.read("Cargo.toml"), cargo.replace("1.1.0", "1.2.0"));
    // a sign of its own, and one package alone
    set(&[], "^1.3").says(0, &["3 lines changed"]);
    assert_eq!(place.read("Cargo.toml").matches("^1.3").count(), 3);
    place.write("Cargo.toml", cargo);
    set(&["--text"], "1.2.0").says(0, &["3 lines changed"]);
    assert_eq!(place.read("Cargo.toml").matches("\"1.2.0\"").count(), 2);
    place.write("Cargo.toml", cargo);
    place
        .run(&["set", "Cargo.toml", "workspace.dependencies.a.version", "1.2.0"])
        .says(0, &["1 line changed"]);
    assert!(place.read("Cargo.toml").contains("a = { version = \"1.2.0\""));
}

#[test]
fn cargo_has_only_texts_for_variables() {
    let start = "[env]\nA = \"x\"\nB = { value = \"x\", force = true }\n";
    let place = Workplace::new(&[(".cargo/config.toml", start), ("Makefile.toml", "[env]\nA = true\n")]);
    let set = |file: &str, words: &[&str]| {
        place.run(&[&["set", file], words].concat()).says(0, &["changed"]);
    };
    set(
        ".cargo/config.toml",
        &[
            "env.C",
            "true",
            "env.A",
            "false",
            "env.B.value",
            "1",
            "env.B.force",
            "false",
        ],
    );
    let expected = "[env]\nA = \"false\"\nB = { value = \"1\", force = false }\nC = \"true\"\n";
    assert_eq!(place.read(".cargo/config.toml"), expected);
    set(".cargo/config.toml", &["env.D", "{ value = \"a\", relative = true }"]);
    assert!(
        place
            .read(".cargo/config.toml")
            .ends_with("D = { value = \"a\", relative = true }\n")
    );
    set(".cargo/*.toml", &["env.C", "1.0"]);
    assert!(place.read(".cargo/config.toml").contains("C = \"1.0\"\n"));
    // cargo-make and others take it
    set("Makefile.toml", &["env.B", "false"]);
    assert_eq!(place.read("Makefile.toml"), "[env]\nA = true\nB = false\n");
}

#[test]
fn changes_and_errors_can_be_json() {
    let place = place();
    let file = "one/Cargo.toml";
    let changed = "{\n  \"written\": true,\n  \"changes\": [\n    {\"file\": \"one/Cargo.toml\", \"document\": null, \"path\": \
                   \"package.version\", \"change\": \"changed\", \"old_line\": 3, \"new_line\": 3, \"comments\": \
                   [{\"line\": 3, \"text\": \"# with two\"}]},\n    {\"file\": \"one/Cargo.toml\", \
                   \"document\": null, \"path\": \"dependencies.log\", \"change\": \"added\", \"new_line\": 6}\n  ],\n  \"skipped\": []\n}\n";
    let set = [
        "set",
        file,
        "package.version",
        "1.1.0",
        "dependencies.log",
        "1",
        "--format",
        "json",
    ];
    place.run(&set).expect(0, changed, &[]);
    let command = |arguments: &[&str]| {
        let ran = place.run(&[arguments, &["--format", "json"]].concat());
        assert_eq!(ran.code, 2);
        ran.output
            .split("\"command\": ")
            .nth(1)
            .unwrap()
            .split('}')
            .next()
            .unwrap()
            .to_string()
    };
    let typo = "\"confq set one/Cargo.toml package.version 2 --format json\"";
    assert_eq!(command(&["set", file, "package.versoin", "2"]), typo);
    // these need a look first, so no script gets them as the corrected command
    assert_eq!(command(&["set", file, "dependencies.serde.workspace", "true"]), "null");
    assert_eq!(command(&["set", "*/Cargo.toml", "package.license", "MIT"]), "null");
}

#[test]
fn the_keys_of_a_table_are_sorted() {
    let text = "[dependencies]\nserde = \"1\" # data\nlog.version = \"0.4\"\n# errors\nanyhow = \"1\"\n\n[features]\nall = [\"b\", \"a\"]\n";
    let place = Workplace::new(&[("a/Cargo.toml", text), ("b/Cargo.toml", ONE)]);
    let sort = ["sort", "a/Cargo.toml", "dependencies"];
    let trial = place.run(&["sort", "a/Cargo.toml", "dependencies", "-n"]);
    assert!(
        trial.code == 0 && trial.output.contains(" anyhow = \"1\"\n+log.version = \"0.4\"\n+serde"),
        "{}",
        trial.output
    );
    assert_eq!(place.read("a/Cargo.toml"), text);
    place
        .run(&sort)
        .says(0, &["changed a/Cargo.toml (2 lines added, 2 removed"]);
    let sorted = "[dependencies]\n# errors\nanyhow = \"1\"\nlog.version = \"0.4\"\nserde = \"1\" # data\n\n[features]\nall = [\"b\", \"a\"]\n";
    assert_eq!(place.read("a/Cargo.toml"), sorted);
    place.run(&sort).expect(0, "", &["nothing is different"]);
    let list = ["sort", "a/Cargo.toml", "features.all"];
    let tip = "tip: confq sort a/Cargo.toml features.all --values sorts it";
    place
        .run(&list)
        .says(2, &["features.all is a list of single values", tip]);
    let many = ["sort", "*/Cargo.toml", "[**].all", "--values", "--format", "json"];
    let ran = place.run(&many);
    assert!(
        ran.code == 0
            && ran
                .output
                .contains("\"path\": \"features.all\", \"change\": \"changed\""),
        "{}",
        ran.output
    );
    assert_eq!(
        place.read("a/Cargo.toml"),
        sorted.replace("\"b\", \"a\"", "\"a\", \"b\"")
    );
}

#[test]
fn a_table_gets_another_name_in_all_its_headers() {
    let text = "[dependencies.log] # why\nversion = \"1\"\n\n[features]\nall = [\"dep:log\"]\n\n[dependencies]\nserde = \"1\"\n";
    let place = Workplace::new(&[("a/Cargo.toml", text), ("b/Cargo.toml", ONE)]);
    let note = "note: a/Cargo.toml: line 5: log is also at features.all[0], nothing changes there";
    let rename = ["rename", "a/Cargo.toml", "dependencies.log", "logging"];
    place
        .run(&rename)
        .says(0, &[note, "changed a/Cargo.toml (1 line changed"]);
    assert_eq!(place.read("a/Cargo.toml"), text.replace("s.log]", "s.logging]"));
    place.run(&rename).says(0, &[]);
    let many = ["rename", "*/Cargo.toml", "dependencies", "dev-dependencies"];
    let listed = "a/Cargo.toml:1  dependencies  renamed to dev-dependencies\nb/Cargo.toml:5  dependencies  renamed to dev-dependencies\n";
    place.run(&many).expect(0, "", &[listed]);
    let new = text.replace("s.log]", "s.logging]").replace("[dep", "[dev-dep");
    assert_eq!(place.read("a/Cargo.toml"), new);
    let json = ["rename", "b/Cargo.toml:1", "project", "--format", "json"];
    let change = "\"path\": \"package\", \"change\": \"removed\", \"old_line\": 1},\n    \
                  {\"file\": \"b/Cargo.toml\", \"document\": null, \"path\": \"project\", \"change\": \"added\", \"new_line\": 1}";
    let ran = place.run(&json);
    assert!(ran.code == 0 && ran.output.contains(change), "{}", ran.output);
    let quoted = ["rename", "b/Cargo.toml", "project.name", "'the name'"];
    let message = "did you mean confq rename b/Cargo.toml project.name 'the name'";
    place
        .run(&quoted)
        .says(2, &["the quotes in 'the name' would be a part of the new key", message]);
    let there = ["rename", "b/Cargo.toml", "project.name", "version"];
    let message = "b/Cargo.toml: project.name cannot be renamed: the key version is there already, on line 3";
    place.run(&there).says(2, &[message]);
}

#[test]
fn very_many_levels_are_refused_also_with_a_small_stack() {
    let deep = format!("a = {}1{}\n", "{a = ".repeat(190), "}".repeat(190));
    let place = Workplace::new(&[("a.toml", "x = 1\n"), ("deep.toml", &deep)]);
    let path = vec!["b"; 3000].join(".");
    for arguments in [
        &["set", "a.toml", &path, "1", "--create"][..],
        &["set", "deep.toml", "b", "1"],
    ] {
        let ran = place.run_with_small_stack("", arguments);
        ran.says(2, &["more than 50 tables are in each other"]);
    }
    assert_eq!(
        (place.read("a.toml"), place.read("deep.toml")),
        ("x = 1\n".into(), deep)
    );
    // the path and the new value together, and a file that is valid for others
    let path = vec!["b"; 51].join(".");
    let ran = place.run(&["set", "a.toml", &path, "[1]", "--create"]);
    ran.says(2, &["error: a.toml: more than 50 tables are in each other\n"]);
    assert!(!ran.messages.contains("mistake"), "{}", ran.messages);
    let ran = place.run(&["get", "deep.toml", "a"]);
    ran.says(
        2,
        &["error: deep.toml: line 1, column 256: more than 50 tables are in each other\n"],
    );
    place.run(&["set", "a.toml", &path, "1", "--create"]).says(0, &[]);
}

#[test]
fn json_from_get_goes_straight_back_in() {
    let text = "# why\n[package]\nname = 'one' # it\nsince = 2026-01-02\n\n[dependencies]\nserde = \"1\"\n\n[[bin]]\nname = \"a\"\n";
    let place = Workplace::new(&[("Cargo.toml", text)]);
    for path in ["", "package", "bin", "bin[0]", "dependencies"] {
        let ran = place.run(&["get", "Cargo.toml", path, "--format", "json"]);
        let data = ran.output.split_once("\"data\": ").unwrap().1;
        let json = data.trim_end().strip_suffix("}\n]").unwrap();
        place.run(&["set", "Cargo.toml", path, json]).expect(0, "", &[]);
        assert_eq!(place.read("Cargo.toml"), text, "{path:?}");
    }
    let json = "{\"serde\": {\"version\": \"1.0\", \"features\": [\"derive\"]}, \"log\": \"0.4\"}";
    place
        .run(&["set", "Cargo.toml", "dependencies", json])
        .says(0, &["1 line changed, 1 added"]);
    let new = "log = \"0.4\"\nserde = { version = \"1.0\", features = [\"derive\"] }\n";
    assert_eq!(place.read("Cargo.toml"), text.replace("serde = \"1\"\n", new));
    place
        .run(&["set", "Cargo.toml", "package", "{\"since\": \"2026-01-03\"}"])
        .says(0, &["note: Cargo.toml: 1 comment in the old value is gone"]);
    place.run(&["set", "Cargo.toml", "package", "[1]"]).says(
        2,
        &[
            "Cargo.toml: package is a table, and the new value is a list (line 2)",
            "tip: name a key in it, or write all of it as { key = \"value\" }",
        ],
    );
    place
        .run(&["set", "Cargo.toml", "package.x", "{\"a\": null}"])
        .says(2, &["Cargo.toml: the new value: TOML has no null, so leave it out"]);
}

#[test]
fn a_whole_table_is_listed_and_shown_as_json() {
    let place = place();
    let version = "{\"version\": \"2.0.0\"}";
    let json = [
        "set",
        "two/Cargo.toml",
        "package",
        version,
        "--format",
        "json",
        "--dry-run",
    ];
    let ran = place.run(&json);
    let change = "{\"file\": \"two/Cargo.toml\", \"document\": null, \"path\": \"package\", \"change\": \"changed\", \
                  \"old\": \"name = \\\"two\\\"\\nversion = '1.0.0'\", \"old_line\": 1, \
                  \"new\": \"version = '2.0.0'\", \"new_line\": 1}";
    assert!(ran.code == 0 && ran.output.contains(change), "{}", ran.output);
    place
        .run(&["set", "*/Cargo.toml", "package", version])
        .says(0, &["2 values in 2 files changed"]);
    let new = TWO.replace("name = \"two\"\nversion = '1", "version = '2");
    assert_eq!(place.read("two/Cargo.toml"), new);
    place
        .run(&["set", "two/Cargo.toml", "bin[*]", "{\"name\": \"a\", \"test\": true}"])
        .says(0, &[]);
    assert_eq!(
        place
            .read("two/Cargo.toml")
            .matches("name = \"a\"\ntest = true\n")
            .count(),
        2
    );
}

#[test]
fn a_new_key_is_named_as_in_yaml() {
    let text = "[package]\nname = \"one\"\nkeywords = [\"a\"]\n\n[dependencies]\nserde = \"1\"\n";
    for (words, notes) in [
        (&["package.license", "MIT"][..], &["package.license is a new key"][..]),
        (
            &["tool.x.y", "1", "tool.x.z", "2", "--create"],
            &["tool is a new key", "tool.x.z is a new key"],
        ),
        (&["x[+]", "1", "--create"], &["x is a new key"]),
        (&["package.keywords[+]", "b"], &[]),
        (
            &["dependencies.serde.features[+]", "b", "--create"],
            &["dependencies.serde was a text and is a table with this version now"],
        ),
    ] {
        let place = Workplace::new(&[("a.toml", text)]);
        let ran = place.run(&[&["set", "a.toml"], words].concat());
        ran.says(0, &[]);
        let said: Vec<&str> = ran
            .messages
            .lines()
            .filter_map(|line| line.strip_prefix("note: a.toml: "))
            .collect();
        assert_eq!(said, notes, "{words:?}");
    }
}

#[test]
fn a_mistyped_file_a_folder_and_combine_know_toml() {
    let place = Workplace::new(&[
        ("one/Cargo.toml", ONE),
        ("one/tsconfig.json", "{\"a\": 1}\n"),
        ("one/tsconfig.yml", "a: 1\n"),
        ("two/Cargo.toml", TWO),
        ("a.yml", "a: 1\n"),
    ]);
    for (typed, meant) in [
        ("one/Crago.toml", "one/Cargo.toml"),
        ("one/Cargo.tmol", "one/Cargo.toml"),
        ("one/tscnofig.json", "one/tsconfig.json"),
        ("one/tsconfig.jsn", "one/tsconfig.json"),
        ("one/tsconfig.yaml", "one/tsconfig.yml"),
    ] {
        let tip = format!("tip: did you mean confq get {meant} a");
        place
            .run(&["get", typed, "a"])
            .says(2, &[&format!("there is no file {typed}"), &tip]);
    }
    let pattern = "tip: a folder means its YAML files, so name TOML with a pattern: 'two/**/Cargo.toml'";
    place
        .run(&["lint", "two"])
        .says(2, &["there are no .yml or .yaml files to look at", pattern]);
    let extend = ["combine", "a.yml", "-o", "two/Cargo.toml", "--extend"];
    let message = "error: nothing was added to two/Cargo.toml: this is TOML, and files can only be added to YAML\n";
    place.run(&extend).expect(2, "", &[message]);
    assert_eq!(place.read("two/Cargo.toml"), TWO);
    // YAML with this name gets its files as before
    place.write("b.toml", "b: 1\n");
    place
        .run(&["combine", "a.yml", "-o", "b.toml", "--extend"])
        .says(0, &[]);
    assert_eq!(place.read("b.toml"), "b: 1\na.yml:\n  a: 1\n");
}
