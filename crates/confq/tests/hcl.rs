//! The commands that also know HCL, the language of Terraform.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const MAIN: &str = "# web\nresource \"aws_instance\" \"web\" {\n  ami   = \"ami-1\" // new\n  count = var.count\n\n  ingress {\n    from_port = 80\n  }\n  ingress {\n    from_port = 443\n  }\n}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("main.tf", MAIN),
        ("a.yml", "a: 1\n"),
        ("broken.tf", "a = 1\nb {\n"),
        ("old.hcl", "a: no # x\nb:\n  c: 2\n"),
    ])
}

#[test]
fn values_are_read_and_changed_by_blocks_and_labels() {
    let place = place();
    let first = "resource.aws_instance.web.ami\tami-1\nresource.aws_instance.web.count\tvar.count\n\
                 resource.aws_instance.web.ingress[0].from_port\t80\nresource.aws_instance.web.ingress[1].from_port\t443\n";
    place.run(&["paths", "main.tf"]).expect(0, first, &[]);
    let port = "resource.aws_instance.web.ingress[from_port=443].from_port";
    place.run(&["get", "main.tf", port]).expect(0, "443\n", &[]);
    place
        .run(&["set", "main.tf", port, "8443"])
        .says(0, &["1 line changed"]);
    let ami = ["set", "main.tf", "resource.aws_instance.web.ami", "ami-2"];
    place.run(&ami).says(0, &["1 line changed"]);
    assert_eq!(
        place.read("main.tf"),
        MAIN.replace("443", "8443").replace("ami-1", "ami-2")
    );
    let first = ["delete", "main.tf", "resource.aws_instance.web.ingress[0]"];
    place.run(&first).says(0, &["3 lines removed"]);
}

#[test]
fn a_comment_above_two_items_stays_if_both_are_deleted() {
    let text = "ports = [\n  # ask Ada\n  80, 81,\n  443\n]\n";
    let place = Workplace::new(&[("a.tfvars", text), ("a.toml", text)]);
    for file in ["a.tfvars", "a.toml"] {
        place
            .run(&["delete", file, "ports[0]", "ports[1]"])
            .says(0, &["1 line removed"]);
        assert_eq!(place.read(file), text.replace("  80, 81,\n", ""));
    }
}

#[test]
fn the_list_of_changes_has_the_line_and_what_changed() {
    let place = place();
    let ami = "resource.aws_instance.web.ami";
    let list = |change: &str| {
        format!(
            "  \"changes\": [\n    {{\"file\": \"main.tf\", \"document\": null, \"path\": \"{ami}\", {change}}}\n  ],\n"
        )
    };
    let changed = "\"change\": \"changed\", \"old\": \"ami-1\", \"old_line\": 3, \"new\": \"ami-2\", \"new_line\": 3, \
                   \"comments\": [{\"line\": 3, \"text\": null}]";
    let ran = place.run(&["set", "main.tf", ami, "ami-2", "-n", "--format", "json"]);
    assert!(ran.output.contains(&list(changed)), "{}", ran.output);
    let ran = place.run(&["delete", "main.tf", ami, "-n", "--format", "json"]);
    let removed =
        "\"change\": \"removed\", \"old\": \"ami-1\", \"old_line\": 3, \"comments\": [{\"line\": 3, \"text\": null}]";
    assert!(ran.output.contains(&list(removed)), "{}", ran.output);
    place
        .run(&["set", "ma*.tf", "resource.aws_instance.web.ingress[1].from_port", "1"])
        .says(
            0,
            &["main.tf:10  resource.aws_instance.web.ingress[1].from_port  changed"],
        );
}

#[test]
fn a_broken_file_is_explained_and_stays() {
    let place = place();
    place.run(&["lint", "main.tf"]).expect(0, "", &[]);
    place.run(&["lint", "broken.tf"]).says(1, &[]);
    place
        .run(&["set", "broken.tf", "a", "2"])
        .says(2, &["this is not valid HCL"]);
    assert_eq!(place.read("broken.tf"), "a = 1\nb {\n");
    let message = "this is HCL, and only get, paths, set, delete, lint, diff and log can read it";
    for command in [
        vec!["split", "main.tf"],
        vec!["rename", "main.tf", "resource.aws_instance.web", "shop"],
        vec!["sort", "main.tf", "resource"],
        vec!["move", "main.tf", "resource.aws_instance.web.ami", "ami"],
        vec!["validate", "main.tf"],
    ] {
        place.run(&command).says(2, &[message]);
    }
}

#[test]
fn what_worked_before_still_works() {
    let place = place();
    place.run(&["lint", "."]).expect(0, "", &["1 file"]);
    place.run(&["get", "old.hcl", "b.c"]).expect(0, "2\n", &[]);
    place.run(&["set", "old.hcl", "b.c", "3"]).says(0, &[]);
    assert_eq!(place.read("old.hcl"), "a: no # x\nb:\n  c: 3\n");
    place.run(&["split", "old.hcl", "-o", "parts"]).says(0, &[]);
}

#[test]
fn names_and_blocks_are_added() {
    let place = place();
    let web = "resource.aws_instance.web";
    place
        .run(&["set", "main.tf", &format!("{web}.tags"), "{ Env = \"test\" }"])
        .says(0, &["1 line added"]);
    place
        .run(&["set", "main.tf", &format!("{web}.tags.Owner"), "me"])
        .says(0, &["1 line changed"]);
    let bucket = ["set", "main.tf", "resource.aws_s3_bucket.logs.bucket", "my-logs"];
    place.run(&bucket).says(2, &["--create adds all of it"]);
    place.run(&[&bucket[..], &["--create"]].concat()).says(0, &["added"]);
    let new = place.read("main.tf");
    let expected = "  tags  = { Env = \"test\", Owner = \"me\" }\n";
    assert!(
        new.contains(expected)
            && new.ends_with("}\n\nresource \"aws_s3_bucket\" \"logs\" {\n  bucket = \"my-logs\"\n}\n"),
        "{new}"
    );
    let unclear = format!("{web}.disk.size");
    let disk = ["set", "main.tf", &unclear, "5", "--create"];
    place
        .run(&disk)
        .says(2, &["not clear if it is a block or a map", "disk[+] for a block"]);
}

#[test]
fn a_pattern_changes_many_files() {
    let provider =
        "terraform {\n  required_providers {\n    aws = {\n      version = \"~> 5.0\" # all\n    }\n  }\n}\n";
    let files = ["main.tf", "a/main.tf", ".terraform/modules/b/main.tf"];
    let place = Workplace::new(&files.map(|name| (name, provider)));
    let version = ["set", "**/*.tf", "terraform.required_providers.aws.version", "~> 6.0"];
    place.run(&version).says(0, &["2 values in 2 files changed"]);
    let new = provider.replace("5.0", "6.0");
    assert_eq!(files.map(|name| place.read(name)), [new.as_str(), &new, provider]);
}

#[test]
fn diff_compares_the_meaning() {
    let new = MAIN
        .replace("ami-1", "ami-2")
        .replace("count = var.count", "count   =   var.count");
    let place = Workplace::new(&[("a.tf", MAIN), ("b.tf", &new), ("c.yml", "a: 1\n")]);
    let expected = "~ resource.aws_instance.web.ami: \"ami-1\" -> \"ami-2\"\n";
    place.run(&["diff", "a.tf", "b.tf"]).expect(1, expected, &[]);
    place.run_with(MAIN, &["diff", "-", "b.tf"]).expect(1, expected, &[]);
    place
        .run(&["diff", "a.tf", "a.tf"])
        .says(0, &["no difference in meaning"]);
}

#[test]
fn log_follows_a_block_that_gets_a_second_one() {
    let place = Workplace::new(&[("main.tf", "a {\n  b {\n    c = 1\n  }\n}\n")]);
    let git = |arguments: &[&str]| {
        let names = [
            "-c",
            "user.name=Ada",
            "-c",
            "user.email=ada@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        let done = place.command_of("git", &names).args(arguments).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    git(&["init", "-q"]);
    let commit = |text: &str, message: &str| {
        place.write("main.tf", text);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", message]);
    };
    commit(&place.read("main.tf"), "one");
    commit("a {\n  b {\n    c = 1\n  }\n  b {\n    c = var.x\n  }\n}\n", "two");
    commit(
        "a {\n  b {\n    c = 1 # x\n  }\n  b {\n    c = \"${ var.x }\"\n  }\n}\n",
        "only the layout",
    );
    for (path, has, has_not) in [("a.b[0].c", "one", "two"), ("a.b[1].c", "two", "layout")] {
        let shown = place.run(&["log", "main.tf", path]);
        let text = &shown.output;
        assert!(text.contains(has) && !text.contains(has_not), "{path}: {text}");
    }
}

/// A `.tfvars` file is where the passwords are.
#[test]
fn no_message_shows_a_value() {
    let secret = "hunter2";
    let text = format!("db = \"{secret}\"\nusers = {{ a = \"{secret}\", b = [\"{secret}\"] }}\nx = f(\"{secret}\")\n");
    let broken = [
        format!("db = \"{secret}\n"),
        format!("db = \"{secret}\" \"{secret}\"\n"),
        format!("db = {secret} {secret}\n"),
        format!("db = [\"{secret}\"\n"),
        format!("db = \"{secret}\"\ndb = \"{secret}\"\n"),
        format!("db = {{ a = \"{secret}\", a = \"{secret}\" }}\n"),
        format!("db = \"\\q{secret}\"\n"),
        format!("{secret}\n"),
    ];
    for text in std::iter::once(&text).chain(&broken) {
        let place = Workplace::new(&[("x.tfvars", text), ("y.tfvars", "db = 1\n")]);
        for command in [
            vec!["lint", "x.tfvars"],
            vec!["set", "x.tfvars", "db", "new"],
            vec!["set", "x.tfvars", "users.b[0]", "new"],
            vec!["set", "x.tfvars", "users.c.d", "new"],
            vec!["set", "x.tfvars", "users", "1"],
            vec!["set", "x.tfvars", "db.a", "new", "--create"],
            vec!["set", "x.tfvars", "x", "1"],
            vec!["set", "x.tfvars", "new", "1 +", "--yaml"],
            vec!["set", "*.tfvars", "db", "new"],
            vec!["get", "x.tfvars", "users.z"],
            vec!["get", "x.tfvars", "db.z"],
            vec!["delete", "x.tfvars", "users"],
            vec!["split", "x.tfvars"],
        ] {
            let shown = place.run(&command);
            let shown = shown.output + &shown.messages;
            // the name of a line without a value
            let is_name = text.starts_with(secret) && command[0] == "lint";
            assert!(is_name || !shown.contains(secret), "{command:?} on {text:?}: {shown}");
            place.write("x.tfvars", text);
        }
    }
}

#[test]
fn a_block_goes_through_json_and_back() {
    let place = place();
    let web = "resource.aws_instance.web";
    let shown = place.run(&["get", "main.tf", web, "--format", "json"]);
    let data =
        "[{\"ami\": \"ami-1\", \"count\": \"${var.count}\", \"ingress\": [{\"from_port\": 80}, {\"from_port\": 443}]}]";
    let line = format!(
        "[\n  {{\"file\": \"main.tf\", \"document\": null, \"path\": \"{web}\", \"line\": 2, \"type\": \"seq\", \"value\": null, \
         \"comments\": [{{\"line\": 1, \"text\": \"# web\"}}], \"data\": {data}}}\n]\n"
    );
    shown.expect(0, &line, &[]);
    let item = place.run(&["get", "main.tf", &format!("{web}[0]"), "--format", "json"]);
    let line = line.replacen("web\"", "web[0]\"", 1).replace("seq", "map");
    let line = line.replace("[{\"ami", "{\"ami").replace("}]}]}", "}]}}");
    item.expect(0, &line, &[]);
    let count = format!("{web}.count");
    let types = place.run(&["paths", "main.tf", &count, "--format", "json"]);
    let expected = "\"type\": \"expression\", \"value\": \"var.count\", \"data\": \"${var.count}\"";
    assert!(types.output.contains(expected), "{}", types.output);
    place.run(&["set", "main.tf", web, data]).says(0, &[]);
    assert_eq!(place.read("main.tf"), MAIN);
    let new = data.replace("443", "8443").replace("${var.count}", "${var.more}");
    place.run(&["set", "main.tf", web, &new]).says(0, &["2 lines changed"]);
    let expected = MAIN.replace("443", "8443").replace("var.count", "var.more");
    assert_eq!(place.read("main.tf"), expected);
    // the block alone works too, and so does a copy
    place.write("main.tf", MAIN);
    let block = data.trim_start_matches('[').strip_suffix(']').unwrap();
    place.run(&["set", "main.tf", web, block]).says(0, &[]);
    assert_eq!(place.read("main.tf"), MAIN);
    let copy = ["set", "main.tf", "resource.aws_instance.copy", data];
    place.run(&copy).says(0, &["resource.aws_instance.copy is a new block"]);
    let copy = place.run(&["get", "main.tf", "resource.aws_instance.copy", "--format", "json"]);
    assert!(copy.output.contains(data), "{}", copy.output);
    place.write("main.tf", &expected);
    place
        .run(&["set", "main.tf", web, "5"])
        .says(2, &["is a map with 3 keys"]);
}

#[test]
fn a_star_works_the_same_for_one_block_and_for_several() {
    let one = "resource \"a_b\" \"web\" {\n  name = \"web\"\n  ingress {\n    from = 80\n    to   = 81\n  }\n}\n";
    let two = one.replace("  }\n}", "  }\n  ingress {\n    from = 443\n    to   = 444\n  }\n}");
    let place = Workplace::new(&[("one.tf", one), ("two.tf", &two)]);
    let rule = "resource.a_b.web.ingress[*]";
    let from = &format!("{rule}.from");
    place.run(&["get", "one.tf", from]).expect(0, "80\n", &[]);
    place.run(&["get", "two.tf", from]).expect(0, "80\n443\n", &[]);
    let at_80 = &format!("{rule}.from=80");
    let to = &format!("{rule}.to");
    for file in ["one.tf", "two.tf"] {
        place.run(&["get", file, to, "--where", at_80]).expect(0, "81\n", &[]);
        let names = [
            "get",
            file,
            "resource.a_b[*].name",
            "--where",
            "resource.a_b[*].ingress[*].from=80",
        ];
        place.run(&names).expect(0, "web\n", &[]);
        place.run(&["set", file, to, "82", "--where", at_80]).says(0, &[]);
        place
            .run(&["set", file, &format!("{rule}.new"), "1", "-n"])
            .says(0, &["line"]);
    }
    assert_eq!(place.read("one.tf"), one.replace("81", "82"));
    assert_eq!(place.read("two.tf"), two.replace("81", "82"));
    for file in ["one.tf", "two.tf"] {
        place.run(&["delete", file, rule]).says(0, &[]);
        assert_eq!(place.read(file), "resource \"a_b\" \"web\" {\n  name = \"web\"\n}\n");
    }
}

#[test]
fn a_sentence_says_how_to_reach_hcl() {
    let place = Workplace::new(&[
        ("infra/web/main.tf", MAIN),
        ("infra/x.yml", "a: 1\n"),
        ("tf/main.tf", MAIN),
    ]);
    let tip = "a folder means its YAML files, so name HCL with a pattern: ";
    let name = "resource.aws_instance.web.ami";
    for command in [
        vec!["get", "tf", name],
        vec!["paths", "tf"],
        vec!["set", "tf", name, "x"],
        vec!["lint", "tf"],
    ] {
        place
            .run(&command)
            .says(2, &["there are no .yml", &format!("{tip}'tf/**/*.tf'")]);
    }
    place.run(&["get", "tf/**/*.tf", name]).expect(0, "ami-1\n", &[]);
    // a folder means its YAML files
    place.run(&["lint", "infra"]).says(0, &["1 file"]);
    place
        .run(&["get", "tf/mian.tf", name])
        .says(2, &["there is no file tf/mian.tf", "confq get tf/main.tf"]);
    let note = "standard input is read as YAML, but this looks like HCL. Say what it is, as in --language hcl";
    for (command, code) in [
        (vec!["get", "-", name], 2),
        (vec!["paths", "-"], 0),
        (vec!["lint", "-"], 0),
    ] {
        let ran = place.run_with(MAIN, &command);
        ran.says(code, &[]);
        assert_eq!(ran.messages.matches(note).count(), 1, "{command:?}: {}", ran.messages);
    }
    place
        .run_with("a: {b: 1}\n", &["paths", "-"])
        .expect(0, "a.b\t1\n", &[]);
    place
        .run_with(MAIN, &["diff", "-", "tf/main.tf"])
        .expect(0, "", &["no difference"]);
}

#[test]
fn combine_never_mixes_yaml_and_another_language_without_a_word() {
    let files = [
        ("main.tf", MAIN, "HCL"),
        ("a.toml", "a = 1\n", "TOML"),
        (".env", "A=1\n", "a .env file"),
        ("a.ini", "[a]\nb = 1\n", "an INI file"),
    ];
    for (name, text, language) in files {
        let place = Workplace::new(&[(name, text), ("a.yml", "a: 1\n"), ("b.yml", "b: 2\n")]);
        let ran = place.run(&["combine", "a.yml", "-o", name, "--extend"]);
        let message = format!("nothing was added to {name}: this is {language}, and files can only be added to YAML");
        ran.says(2, &[&message]);
        assert!(!ran.messages.contains("tip"), "{}", ran.messages);
        place.run(&["combine", "a.yml", "-o", name]).says(2, &["--force"]);
        assert_eq!(place.read(name), text);
        let note = format!("{name} becomes a YAML file, although its name stands for {language}");
        place
            .run(&["combine", "a.yml", "-o", name, "--force"])
            .says(0, &[&note]);
        assert_eq!(place.read(name), "a.yml:\n  a: 1\n");
        place
            .run(&["combine", "b.yml", "-o", name, "--extend"])
            .says(0, &[&note]);
        assert_eq!(place.read(name), "a.yml:\n  a: 1\nb.yml:\n  b: 2\n");
    }
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    for (name, is_said) in [
        ("all.json", true),
        ("all.yml", false),
        ("all", false),
        ("all.txt", false),
    ] {
        let ran = place.run(&["combine", "a.yml", "-o", name]);
        let note = "becomes a YAML file, although its name stands for JSON";
        assert_eq!(ran.messages.contains(note), is_said, "{name}: {}", ran.messages);
    }
}
