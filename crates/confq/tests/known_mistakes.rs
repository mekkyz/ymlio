//! Mistakes that must never come back, most of them from taking files apart.

#[cfg(test)]
mod workplace;

use std::fs;
use workplace::Workplace;

/// The files below a folder, with the name of the folder in front.
fn files(place: &Workplace, folder: &str) -> Vec<(String, String)> {
    let start = format!("{folder}/");
    let all = place.all().into_iter();
    all.filter(|(name, content)| name.starts_with(&start) && content != "folder")
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, content)| ((*name).into(), (*content).into()))
        .collect()
}

#[test]
fn keys_and_names_keep_their_capital_letters() {
    let compose = "services:\n  db:\n    environment: {POSTGRES_USER: me, POSTGRES_DB: app}\n";
    let place = Workplace::new(&[
        ("docker-compose.yml", compose),
        ("b.yml", "1\n"),
        ("big.yml", "Config.yml: {DatabaseHost: db}\n"),
        ("case.yml", "Foo: 1\nfoo: 2\n"),
    ]);
    place
        .run(&["combine", "docker-compose.yml", "b.yml", "all.yml"])
        .expect(0, "", &[]);
    place.run(&["split", "all.yml", "-o", "one"]).expect(0, "", &[]);
    assert_eq!(place.read("one/docker-compose.yml"), compose);
    place
        .run(&["split", "big.yml", "-o", "two", "--only", "Config.yml"])
        .expect(0, "{DatabaseHost: db}\n", &["created two/Config.yml"]);
    assert_eq!(
        files(&place, "two"),
        pairs(&[("two/Config.yml", "{DatabaseHost: db}\n")])
    );
    // on some systems this is one file
    place
        .run(&["split", "case.yml", "-o", "three"])
        .expect(2, "", &["line 1 and line 2 give the same file foo.yml"]);
    assert!(!place.path("three").exists());
}

#[test]
fn lists_of_maps_are_taken_and_a_mistake_leaves_the_output_alone() {
    let ports =
        "services:\n  web:\n    volumes:\n      - {type: bind, source: ./a}\n      - type: volume\n        source: b\n";
    let place = Workplace::new(&[
        ("split.yml", "a.yml: {items: [{name: x}]}\n"),
        ("compose.yml", ports),
        ("b.yml", "1\n"),
        ("broken.yml", "a: [\n"),
        ("out.yml", "old: 1\n"),
    ]);
    place.run(&["split", "split.yml", "-o", "one"]).expect(0, "", &[]);
    assert_eq!(place.read("one/a.yml"), "{items: [{name: x}]}\n");
    place
        .run(&["combine", "compose.yml", "b.yml", "-o", "all.yml"])
        .expect(0, "", &[]);
    place.run(&["split", "all.yml", "-o", "two"]).expect(0, "", &[]);
    assert_eq!(place.read("two/compose.yml"), ports);
    place
        .run(&["combine", "b.yml", "broken.yml", "out.yml", "--force"])
        .expect(2, "", &["broken.yml:1: "]);
    assert_eq!(place.read("out.yml"), "old: 1\n");
}

#[test]
fn keys_and_numbers_of_every_kind_stay_as_they_are() {
    let workflow = "on: {push: {branches: [main]}}\nports: {80: http, yes: 1, 1.5: x, ~: none}\n";
    let numbers = "[1000000, 1234567, 12345678901234567, 0.10, 1e3, 007]\n";
    let content = [
        ("parts/a.yml", workflow),
        ("parts/b.yml", numbers),
        ("parts/c.yml", "only a text\n"),
        ("parts/d.yml", "- 1\n- 2\n"),
    ];
    let place = Workplace::new(&[("k8s.yml", "a: 1\n---\na: 2\n")]);
    let indented = |text: &str| text.lines().map(|line| format!("  {line}\n")).collect::<String>();
    let all = |(name, text): &(&str, &str)| format!("{}:\n{}", name.trim_start_matches("parts/"), indented(text));
    place.write("all.yml", &content.iter().map(all).collect::<String>());
    place.run(&["split", "all.yml", "-o", "parts"]).expect(0, "", &[]);
    assert_eq!(files(&place, "parts"), pairs(&content));
    place.run(&["split", "k8s.yml", "-o", "documents"]).expect(0, "", &[]);
    assert_eq!(
        files(&place, "documents"),
        pairs(&[
            ("documents/document-1.yml", "a: 1\n"),
            ("documents/document-2.yml", "a: 2\n")
        ])
    );
}

#[test]
fn no_key_leads_out_of_the_folder() {
    let place = Workplace::new(&[
        ("in/up.yml", "a.yml: 1\n../../escaped.yml: {a: 1}\n"),
        ("p/a.yml", "1\n"),
        ("in/b.yml", "2\n"),
    ]);
    let target = place.path("target/.profile");
    place.write(
        "in/root.yml",
        &format!(
            "a.yml: 1\n{}: {{__RAW: x}}\n",
            target.display().to_string().replace('\\', "/")
        ),
    );
    let before = place.all();
    let out = "leads out of the target folder";
    let root = if cfg!(windows) {
        "starts with a drive letter"
    } else {
        out
    };
    for (file, reason) in [("in/up.yml", out), ("in/root.yml", root)] {
        place
            .run(&["split", file, "-o", "deep/out", "--force"])
            .expect(2, "", &[reason]);
    }
    assert_eq!(place.all(), before);
    // combining never makes such a key
    let combined = place.run(&["combine", "in/../p/a.yml", "in/b.yml", "--stdout"]);
    combined.expect(0, "p/a.yml: 1\nin/b.yml: 2\n", &[]);
    let mut above = place.command(&["combine", "../p/a.yml", "b.yml", "all.yml"]);
    assert!(above.current_dir(place.path("in")).output().unwrap().status.success());
    assert!(!place.read("in/all.yml").contains(".."), "{}", place.read("in/all.yml"));
}

#[test]
fn existing_files_are_never_lost() {
    let place = Workplace::new(&[
        ("a.yml", "precious: data\n"),
        ("x", "precious"),
        ("notes.txt", "precious\n"),
        ("one.yml", "a.yml: {b: 1}\n"),
        ("in.yml", "in.yml: {b: 1}\nc.yml: 1\n"),
        ("gone.yml", "x: {__IMPORT: gone.md}\n"),
        ("raw.yml", "notes: {__RAW: new}\n"),
    ]);
    let before = place.all();
    place
        .run(&["split", "one.yml"])
        .expect(2, "", &["a.yml exists already with other content", "use --force"]);
    place
        .run(&["split", "in.yml", "--force"])
        .expect(2, "", &["would replace the file that is split"]);
    place
        .run(&["split", "gone.yml", "--force"])
        .expect(2, "", &["\"gone.md\" of __IMPORT cannot be read"]);
    assert_eq!(place.all(), before);
    place.run(&["split", "raw.yml", "--force"]).expect(0, "", &[]);
    assert_eq!(place.read("notes.txt"), "precious\n");
}

#[test]
fn only_the_named_parts_are_written_and_shown_as_they_are() {
    let big = "base.yml: {a: 1}\ndatabase.yml: {b: 1}\n.env:\n  __RAW: |\n    A=1\n    B=2\nodd.txt:\n  __RAW: \"a: b: [\\n\"\n";
    let place = Workplace::new(&[("big.yml", big)]);
    place
        .run(&["split", "big.yml", "-o", "out", "--only", "base.yml"])
        .expect(0, "{a: 1}\n", &["created out/base.yml"]);
    assert_eq!(files(&place, "out"), pairs(&[("out/base.yml", "{a: 1}\n")]));
    place
        .run(&["split", "big.yml", "--stdout", "--only", ".env"])
        .expect(0, "A=1\nB=2\n", &[]);
    place
        .run(&["split", "big.yml", "--stdout", "--only", "odd.txt"])
        .expect(0, "a: b: [\n", &[]);
    let names = "the names are base.yml, database.yml, .env, odd.txt";
    place
        .run(&["split", "big.yml", "--only", "base"])
        .expect(2, "", &["there is no part with the name base", names]);
    place
        .run(&["split", "--only"])
        .expect(2, "", &["flag needs an argument: --only"]);
}

#[test]
fn empty_entries_and_odd_names_are_parts_too() {
    let place = Workplace::new(&[("all.yml", "a.yml:\nconf.yml.j2: {a: 1}\nz.yml: 1\n")]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &[]);
    let expected = [
        ("out/a.yml", ""),
        ("out/conf.yml.j2.yml", "{a: 1}\n"),
        ("out/z.yml", "1\n"),
    ];
    assert_eq!(files(&place, "out"), pairs(&expected));
    place
        .run(&["combine", "out", "--into", "all.yml"])
        .expect(0, "", &["all.yml stays as it is"]);
}

#[test]
fn texts_in_folders_are_written_every_time() {
    let place = Workplace::new(&[("conf/note.txt", "n\n"), ("conf/a.yml", "a: 1\n")]);
    place
        .run(&["combine", "conf/note.txt", "conf/a.yml", "all.yml"])
        .expect(0, "", &[]);
    for number in 0..30 {
        let folder = format!("out{number}");
        place.run(&["split", "all.yml", "-o", &folder]).expect(0, "", &[]);
        assert_eq!(place.read(&format!("{folder}/conf/note.txt")), "n\n");
        assert_eq!(place.read(&format!("{folder}/conf/a.yml")), "a: 1\n");
    }
}

/// Every run in these tests also checks that no temporary file is left.
#[test]
fn no_copy_of_a_password_stays_behind() {
    let place = Workplace::new(&[
        ("a.yml", "password: test\n"),
        ("b.yml", "1\n"),
        ("broken.yml", "password: [test\n"),
    ]);
    place.run(&["combine", "a.yml", "b.yml", "all.yml"]).expect(0, "", &[]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &[]);
    place.run(&["set", "a.yml", "password", "other"]).expect(0, "", &[]);
    place.run(&["split", "broken.yml", "-o", "out"]).expect(2, "", &[]);
    place
        .run(&["edit", "a.yml", "password"])
        .expect(2, "", &["the editor \"false\""]);
    let names = [
        "a.yml",
        "all.yml",
        "b.yml",
        "broken.yml",
        "out/",
        "out/a.yml",
        "out/b.yml",
    ];
    assert_eq!(place.names(), names);
}

#[test]
fn a_longer_text_keeps_its_last_value_and_no_name_is_there_twice() {
    let place = Workplace::new(&[("all.yml", "a: 1"), ("b.yml", "x: 1\n"), ("c.yml", "2\n")]);
    place
        .run(&["combine", "b.yml", "c.yml", "all.yml", "--extend"])
        .expect(0, "", &[]);
    assert_eq!(place.read("all.yml"), "a: 1\nb.yml:\n  x: 1\nc.yml: 2\n");
    place
        .run(&["combine", "b.yml", "-o", "all.yml", "--extend"])
        .expect(2, "", &["b.yml"]);
    assert_eq!(place.read("all.yml"), "a: 1\nb.yml:\n  x: 1\nc.yml: 2\n");
}

#[test]
fn a_round_trip_loses_nothing() {
    let odd = "# top comment\nz: &z {b: 1} # side\n\na: *z\nrule: !ruby/regexp '/x/'\n# last\n";
    let note = "  two spaces in front\nand a blank behind \n\n\n";
    let place = Workplace::new(&[("z.yml", odd), ("note.txt", note), ("a.yml", "1\n")]);
    place
        .run(&["combine", "z.yml", "note.txt", "a.yml", "all.yml"])
        .expect(0, "", &[]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &[]);
    assert_eq!(
        files(&place, "out"),
        pairs(&[("out/a.yml", "1\n"), ("out/note.txt", note), ("out/z.yml", odd)])
    );
    fs::write(place.path("picture.dat"), [0xff, 0xd8, 0, 1, 2, 0xfe]).unwrap();
    place
        .run(&["combine", "picture.dat", "a.yml", "more.yml"])
        .expect(2, "", &["picture.dat: this is not UTF-8 text"]);
    assert!(!place.path("more.yml").exists());
}

#[test]
fn imports_are_read_next_to_the_file_and_not_outside() {
    let place = Workplace::new(&[
        ("sub/big.yml", "text.md: {__IMPORT: m1.md}\n"),
        ("sub/m1.md", "hello\n"),
        ("sub/up.yml", "text.md: {__IMPORT: ../secret.txt}\n"),
        ("secret.txt", "secret\n"),
    ]);
    place.run(&["split", "sub/big.yml", "-o", "out"]).expect(0, "", &[]);
    assert_eq!(place.read("out/text.md"), "hello\n");
    place
        .run(&["split", "sub/up.yml", "-o", "two"])
        .expect(2, "", &["--allow-outside"]);
    place.write(
        "sub/root.yml",
        &format!("text.md: {{__IMPORT: {:?}}}\n", place.path("secret.txt")),
    );
    place
        .run(&["split", "sub/root.yml", "-o", "two"])
        .expect(2, "", &["--allow-outside"]);
    assert!(!place.path("two").exists());
}

/// https://github.com/mekkyz/confq/issues/14
#[test]
fn keys_without_an_ending_become_files() {
    let place = Workplace::new(&[(
        "docker-compose.yml",
        "services: {web: 1}\ndata.json: {a: 1}\nexample.com: 2\n",
    )]);
    place
        .run(&["split", "docker-compose.yml", "-o", "out"])
        .expect(0, "", &["created out/services.yml"]);
    let expected = [
        ("out/data.json.yml", "{a: 1}\n"),
        ("out/example.com.yml", "2\n"),
        ("out/services.yml", "{web: 1}\n"),
    ];
    assert_eq!(files(&place, "out"), pairs(&expected));
}

/// https://github.com/mekkyz/confq/issues/13
#[test]
fn the_output_can_be_named_and_is_never_guessed() {
    let place = Workplace::new(&[("a.yml", "1\n"), ("b.yml", "2\n"), ("c.yml", "3\n")]);
    let both = "a.yml: 1\nb.yml: 2\n";
    place
        .run(&["combine", "a.yml", "b.yml", "-o", "out.yml"])
        .expect(0, "", &["created out.yml"]);
    assert_eq!(
        place
            .read("out.yml")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .count(),
        2
    );
    for output in ["-", "--stdout"] {
        place.run(&["combine", "a.yml", "b.yml", output]).expect(0, both, &[]);
    }
    place.run(&["combine", "a.yml", "b.yml", "c.yml"]).expect(
        2,
        "",
        &["c.yml exists and is not from confq", "name the output with -o"],
    );
    assert_eq!(place.read("c.yml"), "3\n");
    assert!(!place.path("-").exists());
}

/// https://github.com/mekkyz/confq/issues/16
#[test]
fn pages_are_written_only_if_somebody_asks() {
    let place = Workplace::new(&[("a.yml", "a: 1\n"), ("b.yml", "1\n")]);
    place
        .run(&["combine", "a.yml", "b.yml", "--stdout"])
        .expect(0, "a.yml:\n  a: 1\nb.yml: 1\n", &[]);
    place.run(&["get", "a.yml", "a"]).expect(0, "1\n", &[]);
    place.run(&["--help"]);
    assert_eq!(place.names(), ["a.yml", "b.yml"]);
    place.run(&["docs", "pages"]).expect(0, "", &[]);
    assert!(place.path("pages/confq-combine.md").exists());
}

#[test]
fn both_crates_bring_their_licence() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let licence = fs::read_to_string(here.join("../../LICENSE")).unwrap();
    assert!(licence.starts_with("MIT License"));
    for folder in [here.to_path_buf(), here.join("../confq-core")] {
        assert_eq!(fs::read_to_string(folder.join("LICENSE")).unwrap(), licence);
    }
}

#[test]
fn the_schemas_bring_their_licence() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    let licence = fs::read_to_string(folder.join("LICENSE")).unwrap();
    assert!(licence.contains("Apache License"));
    let notice = fs::read_to_string(folder.join("NOTICE")).unwrap();
    for file in fs::read_dir(&folder).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        assert!(
            name == "LICENSE" || name == "NOTICE" || notice.contains(&name),
            "{name} is not in NOTICE"
        );
    }
    for owner in [
        "Kubernetes, Copyright The Kubernetes Authors",
        "Kustomize, Copyright The Kubernetes Authors",
        "Copyright 2020 The Compose Specification Authors",
        "Copyright 2013-2018 Docker, Inc.",
        "Copyright (c) 2019 GitHub",
        "Copyright GitHub",
        "Copyright (c) 2011-present GitLab Inc.",
        "Copyright 2015-Current Mads Kristensen and Contributors",
        "Permission is hereby granted, free of charge",
    ] {
        assert!(notice.contains(owner), "{owner} is not in NOTICE");
    }
    assert_eq!(env!("CARGO_PKG_LICENSE"), "MIT AND Apache-2.0");
}

#[test]
fn help_is_a_command_and_standard_input_is_read_from_a_file() {
    let place = Workplace::new(&[("file.yml", "a: 1\n")]);
    let help = place.run(&["help"]);
    help.expect(0, &place.run(&["--help"]).output, &[]);
    assert!(help.output.contains("confq split"), "{}", help.output);
    let mut command = place.command(&["split", "-", "-o", "out"]);
    let input = fs::File::open(place.path("file.yml")).unwrap();
    assert!(command.stdin(input).output().unwrap().status.success());
    assert_eq!(place.read("out/a.yml"), "1\n");
}

/// YAML takes `// always` for text, so the new value ended up in the comment, with the exit code 0.
#[test]
fn a_json_file_with_comments_is_not_damaged() {
    let text =
        "{\n  // the port\n  \"port\": 80, // not 8080\n  \"url\": \"http://a//b\",\n  \"on\": true /* always */\n}\n";
    let place = Workplace::new(&[("p.yml", "[{op: add, path: /new, value: 1}]")]);
    let new = "true, /* always */\n  \"new\": 1";
    for (arguments, old, new) in [
        (&["set", "a.json", "on", "false"][..], "true", "false"),
        (&["set", "a.json", "port", "81"], "80,", "81,"),
        (&["set", "a.json", "url", "x"], "http://a//b", "x"),
        (&["set", "a.json", "new", "1"], "true /* always */", new),
        (&["patch", "a.json", "p.yml"], "true /* always */", new),
        (&["delete", "a.json:4"], "  \"url\": \"http://a//b\",\n", ""),
    ] {
        place.write("a.json", text);
        place.run(arguments).says(0, &["changed a.json"]);
        assert_eq!(place.read("a.json"), text.replace(old, new), "{arguments:?}");
    }
    // YAML takes this comment for the first item
    let list = "[ // one,\n  \"a\", \"b\", \"c\"]\n";
    place.write("a.json", list);
    place.run(&["set", "a.json", "[1]", "x"]).says(0, &["changed a.json"]);
    assert_eq!(place.read("a.json"), list.replace("\"b\"", "\"x\""));
    // these are read as YAML, so the comment is a part of the value
    let stops = "this is JSON with comments, but it is read as YAML, and the change would damage it";
    for (name, text, path) in [
        ("b.yml", list, "[1]"),
        ("b.yml", "{\"on\": true // always\n}\n", "on"),
        (".babelrc", "[1, //x, 2\n3]\n", "[1]"),
    ] {
        place.write(name, text);
        place
            .run(&["set", name, path, "x"])
            .says(2, &[stops, "the ending .json"]);
        assert_eq!(place.read(name), text);
    }
    // the value ends in the comment, and what is behind it there would count
    let off = "{\"a\": 1 // x, \"b\": 2\n}\n";
    place.write("b.yml", off);
    place.run(&["delete", "b.yml", "a"]).says(2, &[stops]);
    assert_eq!(place.read("b.yml"), off);
    place.write("b.yml", "{\"b\": 2,\n\"a\": 1 // x\n}\n");
    place.run(&["delete", "b.yml", "a"]).says(0, &["changed b.yml"]);
    // a text with // in YAML
    for (text, path, after) in [
        ("{\"url\": \"http://a//b\"}\n", "url", "{\"url\": \"x\"}\n"),
        ("{url: http://a//b, c: d // e}\n", "url", "{url: x, c: d // e}\n"),
        ("a: b // c\nd: e\n", "a", "a: x\nd: e\n"),
    ] {
        place.write("b.yml", text);
        place.run(&["set", "b.yml", path, "x"]).says(0, &["changed b.yml"]);
        assert_eq!(place.read("b.yml"), after);
    }
}
