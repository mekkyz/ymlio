//! The help, mistakes on the command line, and what reaches a terminal or a pipe.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

const COMMANDS: &[&str] = &[
    "split",
    "combine",
    "check",
    "merge",
    "get",
    "set",
    "delete",
    "rename",
    "move",
    "sort",
    "edit",
    "patch",
    "paths",
    "why",
    "log",
    "diff",
    "lint",
    "lsp",
    "completion",
    "version",
];

#[test]
fn every_command_has_a_help_with_examples() {
    let place = Workplace::new(&[]);
    let front = place.run(&["--help"]);
    for name in COMMANDS.iter().chain(&["docs"]) {
        let help = place.run(&[name, "--help"]);
        assert_eq!(help.code, 0, "{name}");
        assert!(
            help.output.contains("Examples:\n") && help.output.contains(&format!("Usage: confq {name}")),
            "{name}"
        );
        for other in [vec!["help", *name], vec![*name, "-h"], vec![*name, "--help", "x"]] {
            place.run(&other).expect(0, &help.output, &[]);
        }
        for line in help.output.lines() {
            assert!(line.chars().count() <= 85, "this line of {name} is too long: {line}");
        }
        let is_listed = front.output.contains(&format!("\n  {name} "));
        assert_eq!(is_listed, *name != "docs", "{name}");
    }
    place
        .run(&["help", "gte"])
        .expect(2, "", &["there is no command gte", "did you mean confq help get"]);
}

#[test]
fn the_first_page_says_enough_for_the_usual_changes() {
    let place = Workplace::new(&[("compose.yml", "a: 1\n")]);
    let page = place.run(&["--help"]);
    for word in [
        "--document",
        "--where",
        "--without",
        "--create",
        "[+]",
        "-n shows",
        "confq delete",
    ] {
        assert!(page.output.contains(word), "{word} is missing in {}", page.output);
    }
    for arguments in [["compose.yml", "--help"], ["compose.yml", "-h"]] {
        place.run(&arguments).expect(0, &page.output, &[]);
    }
}

#[test]
fn no_help_has_more_than_52_lines() {
    let place = Workplace::new(&[]);
    for name in COMMANDS {
        // these two are longer and may not grow
        let most = match *name {
            "split" => 60,
            "combine" => 57,
            _ => 52,
        };
        let lines = place.run(&[name, "--help"]).output.lines().count();
        assert!(lines <= most, "the help of {name} has {lines} lines");
    }
}

#[test]
fn only_the_name_is_wrong_use_in_a_script() {
    let place = Workplace::new(&[]);
    let front = place.run(&["help"]);
    place.run(&[]).expect(2, "", &[&front.output]);
}

#[cfg(unix)]
#[test]
fn a_pipe_without_a_name_gets_a_hint() {
    let place = Workplace::new(&[]);
    let front = place.run(&["help"]);
    place.run_with("a: 1\n", &[]).expect(
        2,
        "",
        &[&front.output, "'confq -' reads the file that comes through the pipe"],
    );
}

#[test]
fn mistakes_come_with_the_whole_corrected_command() {
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("parts/web.txt", "x\n")]);
    let before = place.all();
    for (arguments, messages) in [
        (
            vec!["splt"],
            vec![
                "unknown command \"splt\"",
                "did you mean confq split\n",
                "See 'confq --help'",
            ],
        ),
        (
            vec!["gte", "compose.yml", "a[0]"],
            vec!["did you mean confq get compose.yml 'a[0]'"],
        ),
        (
            vec!["xyz"],
            vec!["unknown command \"xyz\", and there is no file with this name"],
        ),
        (vec!["nothing.yml"], vec!["there is no file nothing.yml"]),
        (
            vec!["blame", "compose.yml", "services.db.image"],
            vec!["did you mean confq log compose.yml services.db.image"],
        ),
        (
            vec!["insert", "compose.yml", "patch.yml"],
            vec![
                "there is no command insert",
                "did you mean confq patch compose.yml patch.yml",
            ],
        ),
        (
            vec!["join", "a.yml", "b.yml", "-o", "c.yml"],
            vec![
                "there is no command join",
                "did you mean confq combine a.yml b.yml -o c.yml\n",
            ],
        ),
        (
            vec!["rm", "compose.yml", "services.x"],
            vec!["did you mean confq delete compose.yml services.x\n"],
        ),
        (
            vec!["list", "compose.yml"],
            vec!["did you mean confq paths compose.yml\n"],
        ),
        (vec!["view", "compose.yml"], vec!["did you mean confq compose.yml\n"]),
        (
            vec!["lint"],
            vec!["FILE is missing", "'confq lint .' checks everything"],
        ),
        (
            vec!["compose.yml", "parts/web.txt"],
            vec![
                "only one file can be opened at a time",
                "confq diff compose.yml parts/web.txt compares them",
            ],
        ),
        (
            vec!["get", "compose.yml:0"],
            vec!["compose.yml:0 is not a line, the first one is 1"],
        ),
        (
            vec!["get", "compose.yml:abc"],
            vec!["abc is not a line of compose.yml", "such as compose.yml:10"],
        ),
        (
            vec!["get", "compose.yml:abc:14"],
            vec!["there is no file compose.yml:abc", "did you mean compose.yml\n"],
        ),
        // as in yq, jq, JSONPath and for a folder
        (
            vec!["get", "compose.yml", ".services.web.image"],
            vec!["did you mean confq get compose.yml services.web.image\n"],
        ),
        (
            vec!["get", "compose.yml", "services[\"web\"].image"],
            vec!["did you mean confq get compose.yml services.web.image\n"],
        ),
        (
            vec!["get", "compose.yml", "$.services.web.ports[0]"],
            vec!["did you mean confq get compose.yml 'services.web.ports[0]'\n"],
        ),
        (
            vec!["set", "compose.yml", "services/web/image", "x"],
            vec!["did you mean confq set compose.yml services.web.image x\n"],
        ),
        (
            vec!["get", "compose.yml", ".nothing"],
            vec!["must not start with a dot", "in double quotes"],
        ),
        (
            vec!["compose.yml", "services"],
            vec!["one argument too many", "confq get compose.yml services"],
        ),
        (vec!["compose.yml", "--what"], vec!["unknown flag: --what"]),
        (
            vec!["get", "compose.yaml", "services"],
            vec!["did you mean confq get compose.yml services"],
        ),
        (
            vec!["get", "compose.yml", "web.image"],
            vec![
                "there is nothing at web: the keys are services",
                "did you mean confq get compose.yml services.web.image",
            ],
        ),
        (
            vec!["set", "compose.yml", "services.web.image", "x", "--dryrun"],
            vec![
                "unknown flag: --dryrun",
                "did you mean confq set compose.yml services.web.image x --dry-run",
            ],
        ),
        (
            vec!["split", "compose.yml", "--ta=services"],
            vec!["did you mean confq split compose.yml --at=services"],
        ),
        (
            vec!["split", "compose.yml", "--at", "servces"],
            vec!["did you mean confq split compose.yml --at services"],
        ),
        (
            vec!["split", "compose.yml", "--at"],
            vec!["flag needs an argument: --at", "See 'confq split --help'"],
        ),
        (
            vec!["get", "compose.yml"],
            vec![
                "PATH is missing",
                "confq paths compose.yml lists them",
                "compose.yml:10",
            ],
        ),
        (
            vec!["split", "compose.yml", "--by", "documnt"],
            vec!["did you mean confq split compose.yml --by document"],
        ),
        (
            vec!["diff", "compose.yml", "compose.yml", "--format=jsn"],
            vec!["did you mean confq diff compose.yml compose.yml --format=json"],
        ),
        (
            vec!["lint", "compose.yml", "--format", "sarfi"],
            vec!["did you mean confq lint compose.yml --format sarif"],
        ),
        (vec!["completion", "bsh"], vec!["did you mean confq completion bash"]),
        (
            vec!["check", "compose.yml", "part"],
            vec!["there is no folder part", "did you mean confq check compose.yml parts"],
        ),
        (
            vec![
                "set",
                "compose.yml",
                "name",
                "x",
                "--where",
                "services.db.image=postgre",
            ],
            vec!["tip: confq get compose.yml services.db.image shows the values\n"],
        ),
        (
            vec!["set", "*.yml", "name", "x", "--where", "services.db.image=postgre"],
            vec![
                "the only file in *.yml has no document with services.db.image=postgre\n",
                "tip: confq get '*.yml' services.db.image shows the values\n",
            ],
        ),
        (
            vec!["--them", "dark", "compose.yml"],
            vec!["did you mean confq --theme dark compose.yml"],
        ),
        (
            vec!["--theme", "blue", "compose.yml"],
            vec!["--theme is dark, light or terminal"],
        ),
        (vec!["get"], vec!["FILE is missing"]),
        (
            vec!["get", "compose.yml", "a", "b"],
            vec!["\"b\" is one argument too many"],
        ),
        (
            vec!["get", "compose.yml", "a..b"],
            vec!["has no key after the dot", "See 'confq get --help'"],
        ),
        (
            vec!["set", "compose.yml", "services.web.image=a b"],
            vec![
                "VALUE is missing",
                "did you mean confq set compose.yml services.web.image 'a b'",
            ],
        ),
        (
            vec!["split", "compose.yml", "services"],
            vec![
                "names of parts go after --only",
                "--at services takes apart what is below it",
            ],
        ),
        (vec!["completion", "tcsh"], vec!["SHELL is one of bash"]),
        (vec!["why", ".", "a"], vec![". is a folder", "confq paths ."]),
        (vec!["get", ".", "a"], vec!["the only file in . has no a"]),
        (vec!["set", ".", "a.b", "1"], vec!["the only file in . has no a.b\n"]),
    ] {
        place.run(&arguments).expect(2, "", &messages);
    }
    assert_eq!(place.all(), before);
}

#[test]
fn scripts_never_get_colours() {
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("new.yml", "a: 1\n")]);
    for arguments in [
        vec!["--help"],
        vec!["get", "--help"],
        vec!["compose.yml"],
        vec!["get", "compose.yml", "x"],
        vec!["set", "compose.yml", "services.db.image", "x", "-n"],
        vec!["diff", "compose.yml", "new.yml"],
        vec!["lint", "compose.yml"],
    ] {
        let ran = place.run(&arguments);
        assert!(
            !ran.output.contains('\x1b') && !ran.messages.contains('\x1b'),
            "{arguments:?}"
        );
    }
}

#[test]
fn names_and_texts_cannot_change_the_terminal() {
    let place = Workplace::new(&[
        ("a.yml", "a: 1\n\"\\e[31mred\\a\\u202e\": \"\\e[2J\"\n"),
        ("b.yml", "a: 1\n"),
    ]);
    for arguments in [
        vec!["get", "a.yml", "b"],
        vec!["set", "a.yml", "b.c", "1"],
        vec!["paths", "a.yml"],
        vec!["a.yml"],
        vec!["check", "a.yml", "."],
        vec!["diff", "a.yml", "b.yml"],
        vec!["diff", "a.yml", "b.yml", "--format", "json"],
        vec!["why", "a.yml:2"],
        vec!["split", "a.yml", "--only", "x"],
        vec!["get", "\x1b[31m.yml", "a"],
        vec!["\x1b[31m"],
        vec!["set", "a.yml", "a", "1", "--\x1b[31m"],
        vec!["get", "a.yml", "x", "--document", "\x1b/\x1b"],
    ] {
        let ran = place.run(&arguments);
        let all = ran.output + &ran.messages;
        assert!(
            !all.contains(['\x1b', '\x07', '\u{202e}']),
            "{arguments:?} gives {all:?}"
        );
    }
    place
        .run(&["get", "a.yml", "\"\x1b[31mred\x07\u{202e}\""])
        .expect(0, "\x1b[2J\n", &[]);
}

/// A line break in a key or a value must not start a line that looks like one of confq.
fn has_fake(text: &str) -> bool {
    let mut lines = text.split(['\n', '\r']);
    lines.any(|line| line.trim_start().starts_with("FORGED"))
}

#[test]
fn a_text_with_line_breaks_cannot_fake_a_message() {
    let keys = "\"x\\nFORGED\\tkey\": {\"x\\rFORGED\": \"x\\nFORGED value\"}\n\"y\\nFORGED\": &a [1, 2]\nkind: \"x\\nFORGED kind\"\n\
                metadata: {name: \"x\\nFORGED name\"}\nlist:\n- {name: \"x\\nFORGED item\", a: 1}\n- {name: \"x\\tb\", b: 1}\n";
    let many = (0..20)
        .map(|number| format!(", k{number}: {number}"))
        .collect::<String>();
    let item = format!("- {{name: \"x\\nFORGED item\"{many}}}\n");
    let place = Workplace::new(&[
        ("a.yml", keys),
        ("b.yml", &keys.replace("a: 1", "a: 2").replace("[1, 2]", "[1]")),
        ("two.yml", &format!("{keys}---\n{keys}")),
        ("three.yml", &format!("{keys}---\n{}", keys.replace("1, 2", "1, 3"))),
        ("items.yml", &item),
        ("none.yml", "- 1\n"),
        ("double.yml", "\"x\\nFORGED\": 1\n\"x\\nFORGED\": 2\n"),
        ("patch.json", "[{\"op\": \"remove\", \"path\": \"/x\\nFORGED\"}]"),
        ("parts/z.yml", "1\n"),
    ]);
    let mut faked = Vec::new();
    for arguments in [
        vec!["get", "a.yml", "zz"],
        vec!["get", "a.yml", "\"x\\nFORGED\\tkey\".zz"],
        vec!["get", "a.yml", "list[name=zz]"],
        vec!["get", "a.yml", "list[name=zz].a"],
        vec!["get", "--path", "a.yml:1"],
        vec!["get", "two.yml", "kind"],
        vec!["get", "two.yml", "kind", "--document", "x/y"],
        vec!["set", "a.yml", "zz.b", "1"],
        vec!["set", "a.yml", "\"y\\nFORGED\"", "1", "-n"],
        vec!["set", "a.yml", "\"y\\nFORGED\".zz", "1", "-n"],
        vec!["set", "*.yml", "zz.b", "1"],
        vec!["set", "*.yml", "kind", "new", "--where", "kind=zz"],
        vec!["set", "[ab].yml", "\"y\\nFORGED\"[0]", "7", "-n"],
        vec!["delete", "a.yml", "zz"],
        vec!["delete", "a.yml", "\"x\\nFORGED\\tkey\".zz", "-n"],
        vec!["patch", "a.yml", "patch.json"],
        vec!["paths", "a.yml"],
        vec!["paths", "two.yml"],
        vec!["why", "a.yml", "zz"],
        vec!["why", "a.yml:1"],
        vec!["diff", "a.yml", "b.yml"],
        vec!["diff", "two.yml", "three.yml"],
        vec!["diff", "items.yml", "none.yml"],
        vec!["diff", "none.yml", "items.yml", "--format", "json"],
        vec!["lint", "a.yml", "double.yml"],
        vec!["lint", "double.yml", "--format", "github"],
        vec!["split", "a.yml", "--only", "zz"],
        vec!["split", "a.yml", "-o", "out"],
        vec!["split", "a.yml", "--at", "zz"],
        vec!["split", "two.yml", "-o", "out", "-n"],
        vec!["split", "double.yml", "-o", "out"],
        vec!["check", "a.yml", "parts"],
        vec!["check", "a.yml", "parts", "--format", "json"],
        vec!["combine", "parts", "--into", "a.yml"],
        vec!["combine", "parts", "--into", "a.yml", "--delete", "-n"],
    ] {
        let ran = place.run(&arguments);
        let all = ran.output + &ran.messages;
        if has_fake(&all) {
            faked.push(format!("{arguments:?} gives\n{all}"));
        }
    }
    // the shell for which the program writes the text, and one that also gets the values
    for shell in ["bash", "fish"] {
        let mut tab = place.command(&["--", "confq", "get", "a.yml", ""]);
        let ran = place.finish(tab.env("CONFQ_COMPLETE", shell).output().unwrap());
        assert!(ran.output.contains("list"), "{shell}: {}", ran.output);
        if has_fake(&ran.output) {
            faked.push(format!("the tab key in {shell} gives\n{}", ran.output));
        }
    }
    assert!(faked.is_empty(), "{}", faked.join("\n"));
}

#[test]
fn two_stars_stand_for_no_folder_too() {
    let place = Workplace::new(&[
        ("a.yml", "x: no\n"),
        ("v/b.yml", "x: no\n"),
        ("v/sub/c.yml", "x: no\n"),
        (".hidden/d.yml", "x: no\n"),
    ]);
    let all = ["a.yml", "v/b.yml", "v/sub/c.yml"];
    for (pattern, files) in [
        ("**/*.yml", &all[..]),
        ("**", &all[..]),
        ("v/**/*.yml", &all[1..]),
        ("v/**", &all[1..]),
    ] {
        let output = place.run(&["lint", "--format", "github", pattern]).output;
        let found: Vec<_> = output
            .lines()
            .map(|line| line.split("file=").nth(1).unwrap().split(',').next().unwrap())
            .collect();
        assert_eq!(found, files, "{pattern}");
    }
}

/// Anybody can add a file with such a name in a pull request.
#[cfg(unix)]
#[test]
fn the_action_and_the_hook_check_files_with_odd_names() {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let action = std::fs::read_to_string(project.join("action.yml")).unwrap();
    let step = action.split("- name: Check the files").nth(1).unwrap();
    let lines = step.split("run: |\n").nth(1).unwrap().lines();
    let script: Vec<&str> = lines
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect();
    let place = Workplace::new(&[
        ("a.yml", "country: no\n"),
        ("-h.yml", "a: 1\n"),
        (".github/ci.yaml", "x: no\n"),
        ("vendor/b.yml", "y: no\n"),
    ]);
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_confq"));
    let path = format!(
        "{}:{}",
        program.parent().unwrap().display(),
        std::env::var("PATH").unwrap()
    );
    for (files, exclude, ignore, code, names) in [
        ("**/*.yml", "", "", 1, "a.yml vendor/b.yml"),
        (".", "", "", 1, ".github/ci.yaml a.yml vendor/b.yml"),
        (".", "vendor,.github", "", 1, "a.yml"),
        (".", "vendor, .github", "", 1, "a.yml"),
        (".", "", "boolean-word", 0, ""),
    ] {
        let ran = std::process::Command::new("bash")
            .args([
                "--noprofile",
                "--norc",
                "-e",
                "-o",
                "pipefail",
                "-c",
                &script.join("\n"),
            ])
            .envs([
                ("FILES", files),
                ("EXCLUDE", exclude),
                ("IGNORE", ignore),
                ("PATH", &path),
            ])
            .current_dir(place.path(""))
            .output()
            .unwrap();
        let output = String::from_utf8(ran.stdout).unwrap();
        let found: Vec<_> = output
            .lines()
            .map(|line| line.split("file=").nth(1).unwrap().split(',').next().unwrap())
            .collect();
        assert_eq!(
            (ran.status.code(), found.join(" ")),
            (Some(code), names.to_string()),
            "{files}"
        );
    }
    // pre-commit puts the arguments and then the names after the entry
    let hook = std::fs::read_to_string(project.join(".pre-commit-hooks.yaml")).unwrap();
    assert!(hook.contains("\n  entry: confq lint\n  args: [--]\n"), "{hook}");
    // pre-commit installs the folder of this project, and nothing but the program of this version may come with it
    let package = std::fs::read_to_string(project.join("pyproject.toml")).unwrap();
    let wanted = format!("\ndependencies = [\"confq-cli=={}\"]\n", env!("CARGO_PKG_VERSION"));
    assert!(
        package.contains(&wanted) && hook.contains("\n  language: python\n"),
        "{package}"
    );
    assert!(!project.join("setup.py").exists());
    place.run(&["lint", "--", "-h.yml", "a.yml"]).expect(1, "a.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write \"no\" in quotes if it is a text, or false if it is a switch. (boolean-word)\n", &[]);
}

/// A repository can hold a link to a device, and reading that would never end.
#[cfg(unix)]
#[test]
fn devices_and_pipes_never_block() {
    use std::os::unix::fs::symlink;
    let place = Workplace::new(&[("a.yml", "a: 1\n"), ("f/c.yml", "a: 1\n")]);
    symlink("/dev/zero", place.path("b.yml")).unwrap();
    for name in ["Makefile", "q.yml", "r.yml"] {
        symlink("a.yml", place.path(name)).unwrap();
    }
    symlink("f", place.path("folder")).unwrap();
    let made = std::process::Command::new("mkfifo").arg(place.path("x.yml")).status();
    assert!(made.unwrap().success());
    let notes = [
        "b.yml is not a regular file and is left out",
        "x.yml is not a regular file and is left out",
    ];
    place.run(&["lint", "*.yml"]).expect(0, "", &notes);
    place
        .run(&["get", "b.yml", "a"])
        .expect(2, "", &["b.yml cannot be read: this is a device and not a file"]);
    let ran = place.run(&["lint", "."]);
    ran.expect(
        0,
        "",
        &["note: b.yml, folder, q.yml, r.yml are symbolic links and are left out"],
    );
    place.run(&["set", "*.yml", "a", "2"]).expect(0, "", &notes);
    place
        .run(&["diff", "a.yml", "/dev/null"])
        .expect(1, "~ the whole document: {a: 2} -> null\n", &[]);
    place.run(&["combine", "b.yml", "a.yml", "--stdout"]).expect(
        2,
        "",
        &["b.yml cannot be read: this is a device and not a file"],
    );
}

/// The system says that this file is empty, and reading it never ends.
#[cfg(target_os = "linux")]
#[test]
fn a_link_to_an_endless_file_does_not_fill_the_memory() {
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    std::os::unix::fs::symlink("/proc/self/pagemap", place.path("b.yml")).unwrap();
    for arguments in [
        vec!["lint", "*.yml"],
        vec!["get", "b.yml", "a"],
        vec!["combine", "a.yml", "b.yml", "--stdout"],
        vec!["combine", "a.yml", "-o", "b.yml"],
    ] {
        let message = "b.yml cannot be read: this file does not end";
        place.run(&arguments).expect(2, "", &[message]);
    }
    place.tab(&["get", "b.yml", "a"]).says(0, &[]);
}

#[test]
fn many_templates_are_named_in_one_line() {
    let files: Vec<(String, &str)> = (0..20)
        .map(|number| (format!("t/{number:02}.yaml"), "{{ if .x }}\na: 1\n{{ end }}\n"))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), *text)).collect();
    let place = Workplace::new(&files);
    let note = "not everything is checked in 20 templates, because they are not YAML before they have run: \
                t/00.yaml, t/01.yaml, t/02.yaml and 17 more";
    let ran = place.run(&["lint", "t"]);
    ran.expect(0, "", &[note, "no findings in 0 files"]);
    assert_eq!(ran.messages.lines().count(), 2, "{}", ran.messages);
    place.run(&["lint", "t", "--exclude", "0*.yaml,1[0-8].yaml"]).expect(
        0,
        "",
        &["note: t/19.yaml: template, not everything is checked (line 2"],
    );
}

#[test]
fn a_likely_mistake_in_a_template_changes_no_answer() {
    let right = "{{- if .Values.on }}\nkind: Pod\nmetadata:\n  name: {{ .Values.name }}\n  labels: {}\n{{- end }}\n";
    let wrong = right.replace("name:", "name");
    let place = Workplace::new(&[("c/a.yaml", right), ("c/b.yaml", &wrong)]);
    let words = "probably a mistake: a colon is missing. Write a colon and a space after the key. This is a template";
    for format in ["text", "json", "github"] {
        let ran = place.run(&["lint", "c", "--format", format]);
        let output = if format == "json" { "[]\n" } else { "" };
        let note = match format {
            "github" => format!("\n::notice file=c/b.yaml,line=4,col=3,title=syntax::{words}"),
            _ => format!("note: c/b.yaml:4:3: {words}"),
        };
        ran.expect(0, output, &[&note, "no findings in 0 files"]);
        assert_eq!(ran.messages.matches("probably").count(), 1, "{}", ran.messages);
    }
    // like JSON, it has the findings alone
    let sarif = |name: &str| place.run(&["lint", name, "--format", "sarif"]);
    sarif("c/b.yaml").says(0, &["note: c/b.yaml:4:3: "]);
    assert!(sarif("c/b.yaml").output == sarif("c/a.yaml").output);
    place
        .run(&["lint", "c/b.yaml", "--ignore", "syntax"])
        .says(0, &["not everything is checked"]);
    // with whole values alone, it is read as a normal file
    let values = Workplace::new(&[("a.yaml", "name: {{ .Values.name }}\nimage x\n")]);
    let ran = values.run(&["lint", "a.yaml"]);
    assert!(
        ran.output
            .contains("a.yaml:2:8: This is not valid YAML: a colon is missing")
    );
    ran.says(1, &["2 findings in 1 file"]);
}

/// GitHub and GitLab take a finding with another mark for a new one.
#[test]
fn a_finding_has_the_same_mark_in_every_version() {
    let place = Workplace::new(&[
        ("a.yml", "a: 1\nb: 1.10\n"),
        ("schema.json", r#"{"properties": {"a": {"type": "string"}}}"#),
    ]);
    for (call, format, mark) in [
        ("lint a.yml", "sarif", "d53ff68ea52020d5:1"),
        ("lint a.yml", "gitlab", "4ad7d0d7cb6af4fd"),
        ("validate a.yml --schema schema.json", "sarif", "b25140fc95f41b2b:1"),
        ("validate a.yml --schema schema.json", "gitlab", "61092519f097fa86"),
    ] {
        let words: Vec<&str> = call.split(' ').chain(["--format", format]).collect();
        let output = place.run(&words).output;
        assert!(output.contains(&format!("\"{mark}\"")), "{output}");
    }
}

#[test]
fn a_note_says_where_a_template_cannot_be_read() {
    let text = "a: {{ .Values.x }}-y\nb: no\n{{ .Values.k }} c\nd: 1\n";
    let place = Workplace::new(&[("c/a.yaml", text), ("b.yaml", &text.replace(" c\n", ": c\n"))]);
    let words = "note: c/a.yaml: confq cannot read this template from line 3 on, so its values are not checked";
    let ran = place.run(&["lint", "c/a.yaml"]);
    ran.expect(0, "", &[words]);
    assert!(!ran.messages.contains("without quotes"), "{}", ran.messages);
    let ran = place.run(&["lint", "b.yaml"]);
    ran.expect(0, "", &["note: b.yaml: line 2: yes, no, on or off without quotes"]);
    assert!(!ran.messages.contains("cannot read"), "{}", ran.messages);
    // the line of the likely mistake says enough
    let likely = Workplace::new(&[("a.yaml", &text.replace("{{ .Values.k }}", "k"))]);
    let ran = likely.run(&["lint", "a.yaml"]);
    ran.expect(0, "", &["note: a.yaml:3:"]);
    assert!(!ran.messages.contains("cannot read"), "{}", ran.messages);
}

#[test]
fn values_in_a_template_change_no_answer() {
    let text = "{{- if .Values.on }}\nkind: Pod\ndebug: no\nother: off\nzip: 01234\n{{- end }}\n";
    let place = Workplace::new(&[("a.yaml", text)]);
    for format in ["text", "json"] {
        let ran = place.run(&["lint", "a.yaml", "--format", format]);
        let output = if format == "json" { "[]\n" } else { "" };
        let words = "note: a.yaml: lines 3, 4: yes, no, on or off without quotes. Programs with YAML 1.1";
        ran.expect(
            0,
            output,
            &[words, "note: a.yaml: line 5: A number with a zero in front. "],
        );
        assert!(!ran.messages.contains("01234"), "{}", ran.messages);
    }
    place.run(&["lint", "a.yaml", "--format", "github"]).expect(
        0,
        "",
        &["\n::notice file=a.yaml,line=5,col=6,title=leading-zero::A number with"],
    );
    let sarif = place.run(&["lint", "a.yaml", "--format", "sarif"]);
    sarif.says(0, &["note: a.yaml: line 5: A number with a zero in front. "]);
    assert!(sarif.output.contains("\"results\": []"), "{}", sarif.output);
    assert!(!sarif.output.contains("startLine"), "{}", sarif.output);
    let many = "- a: 1\n  a: 2\n".repeat(30) + "- b: no\n- b: {{ .Values.x }}\n";
    let many = Workplace::new(&[("a.yaml", &many)]);
    for (format, start, hidden) in [("text", "note: a.yaml: line ", 11), ("github", "::notice ", 11)] {
        let ran = many.run(&["lint", "a.yaml", "--format", format]);
        ran.says(
            0,
            &[&format!(
                "note: a.yaml: {hidden} more notes, shown when the ones above are corrected"
            )],
        );
        assert_eq!(ran.messages.matches(start).count(), 20, "{}", ran.messages);
    }
    let twice = Workplace::new(&[("a.yaml", "a: {{ .Values.x }}\npassword: hunter2\npassword: hunter3\n")]);
    let ran = twice.run(&["lint", "a.yaml"]);
    ran.expect(
        0,
        "",
        &["note: a.yaml: line 3: The same key is already on line 2 in this map. Many programs take the last"],
    );
    assert!(!ran.messages.contains("hunter"), "{}", ran.messages);
    place
        .run(&["lint", "a.yaml", "--ignore", "boolean-word,leading-zero"])
        .says(0, &["not everything is checked"]);
}

#[cfg(unix)]
#[test]
fn a_file_name_starts_no_line_of_its_own() {
    let template = "{{- if .x }}\na: 1\nb 2\nc: 3\n{{- end }}\n";
    for (count, text, code) in [
        (1, template, 0),
        (4, template, 0),
        (1, "x:\n  -\"a\"\n", 0),
        (1, "a: 1\nb\nc: 2\n", 1),
        (1, "{{ if x }}\n<<<<<<< HEAD\na: 1\n", 1),
        (1, "# confq: ignore nothing\na: 1\n", 2),
    ] {
        let names: Vec<String> = (0..count)
            .map(|number| format!("c/{number}\n::error::b.yaml"))
            .collect();
        let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), text)).collect();
        let place = Workplace::new(&files);
        for format in ["text", "json", "github", "sarif"] {
            let ran = place.run(&["lint", "c", "--format", format]);
            ran.says(code, &["::error::b.yaml"]);
            assert!(!ran.messages.contains("\n::error"), "{}", ran.messages);
        }
    }
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    std::os::unix::fs::symlink(place.path("a.yml"), place.path("b\n::error::c.yml")).unwrap();
    for arguments in [
        ["lint", "."],
        ["lint", "d\n::error::e.yml"],
        ["lint", "d\n::error::*.yml"],
    ] {
        let ran = place.run(&arguments);
        assert!(
            ran.messages.contains("::error::") && !ran.messages.contains("\n::error"),
            "{}",
            ran.messages
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn an_answer_that_cannot_be_written_is_an_error() {
    use std::process::Stdio;
    let place = Workplace::new(&[("a.yml", "a: no\n"), ("b.yml", "a: 1\n")]);
    for arguments in [
        vec!["get", "a.yml", "a"],
        vec!["a.yml"],
        vec!["diff", "a.yml", "b.yml"],
        vec!["lint", "a.yml"],
        vec!["version"],
        vec!["split", "a.yml", "--dry-run"],
        vec!["why", "a.yml", "a"],
        vec!["--help"],
    ] {
        let full = std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
        let status = place
            .command(&arguments)
            .stdout(Stdio::from(full))
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2), "{arguments:?}");
    }
}

/// The file of the examples, the same as on the pages about the commands.
#[cfg(unix)]
const SHOP: &str = "services:\n  web:\n    image: nginx:1.27   # the page\n    ports: [\"80:80\"]\n    environment: {DEBUG: no}\n  \
                    db:\n    image: postgres:17\n    privileged: true\n";

/// Runs every example of the help. Small scripts stand in for other programs.
#[cfg(unix)]
#[test]
fn every_example_of_the_help_works() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let stand_ins = [
        (
            "kubectl",
            "case \"$*\" in *deployments*) printf 'items:\\n  - {metadata: {name: web}}\\n';; *service*) printf 'metadata: {name: web, uid: 1}\\nspec: {clusterIP: 10.0.0.1}\\nstatus: {}\\n';; *) cat > /dev/null;; esac",
        ),
        ("helm", "printf 'a: 1\\n'"),
        (
            "git",
            "case $1 in merge-base) echo first;; show) case $2 in first:*) printf 'n: 1\\nm: 1\\n';; *) cat compose.yml;; esac;; *) exec \"$(PATH=${PATH#*:}; command -v git)\" \"$@\";; esac",
        ),
        ("code", "test \"$1\" = --wait && test -f \"$2\""),
        ("fzf", "head -n 1"),
    ];
    let files = [
        ("compose.yml", SHOP),
        ("compose.new.yml", SHOP),
        ("app.yml", "port: 80\n"),
        ("database.yml", "port: 5432\n"),
        ("notes.txt", "x\n"),
        ("cache.yml", "port: 6379\n"),
        ("service.yml", "metadata: {name: web}\n"),
        ("post.md", "---\ntitle: Our first post\n---\n\n# Hello\n"),
        ("content/post.md", "---\ntitle: Our first post\n---\n"),
        ("new.yml", "n: 1\n"),
        ("base.yml", "a: 1\nb: 1\n"),
        ("ours.yml", "a: 2\nb: 1\n"),
        ("theirs.yml", "a: 1\nb: 2\n"),
        ("old.yml", "n: 2\n"),
        ("my.yml", "n: 2\nm: 1\n"),
        ("other.yml", SHOP),
        (
            "k8s.yml",
            "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web, namespace: shop}\nspec: {replicas: 1, paused: no, containers: [{image: ghcr.io/shop/web:2.0}]}\n\
             ---\napiVersion: v1\nkind: Service\nmetadata: {name: web, labels: {app: web}}\n",
        ),
        (
            "config.yml",
            "app.yml:\n  port: 80\ndatabase.yml:\n  port: 5432\nnotes.txt:\n  __RAW: |\n    x\n",
        ),
        ("patch.yml", "- {op: remove, path: /services/db}\n"),
        ("Cargo.toml", "package.name = \"shop\"\ndependencies.log = \"1\"\n"),
        (
            "old/Cargo.toml",
            "dependencies = { log = '1' }\n[package]\nname = 'shop'\n",
        ),
        ("home/.config/fish/completions/x", ""),
        ("functions/x", ""),
    ];
    let tools = Workplace::new(&[]);
    symlink(env!("CARGO_BIN_EXE_confq"), tools.path("confq")).unwrap();
    for (name, script) in stand_ins {
        tools.write(name, &format!("#!/bin/sh\n{script}\n"));
        std::fs::set_permissions(tools.path(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", tools.path("").display(), std::env::var("PATH").unwrap());
    let place = Workplace::new(&[]);
    let mut count = 0;
    for name in COMMANDS.iter().chain(&["docs"]) {
        let help = place.run(&[name, "--help"]).output;
        for line in help.split("\nExamples:\n").nth(1).unwrap().lines() {
            // an explanation comes after at least three spaces
            let example = line.trim().split("   ").next().unwrap();
            let place = Workplace::new(&files);
            for split in [
                vec!["config.yml", "-o", "config"],
                vec!["k8s.yml", "-o", "k8s"],
                vec!["compose.yml", "--at", "services", "-o", "services"],
            ] {
                place.run(&[vec!["split"], split].concat()).expect(0, "", &[]);
            }
            let script = "git init -q && git add -A && git commit -q -m first";
            let conflict =
                "change() { sed \"s/nginx:1.27/nginx:$1/; s/postgres:17/postgres:$2/\" compose.new.yml > compose.yml; }
                            git checkout -q -b update && change 1.28 18 && git commit -q -a -m update
                            git checkout -q - && change 1.29 16 && git commit -q -a -m other
                            ! git merge -q update > /dev/null";
            let script = if example.starts_with("confq merge compose.yml") {
                format!("{script}\n{conflict}")
            } else {
                script.into()
            };
            let made = std::process::Command::new("sh")
                .args(["-c", &script])
                .envs(["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].map(|name| (name, "test")))
                .envs(["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"].map(|name| (name, "test@example.org")))
                .current_dir(place.path(""))
                .status();
            assert!(made.unwrap().success());
            // these make a new config.yml, and combine does not drop the entries of an old one
            if example.contains("combine") && !example.contains("--into") && !example.contains("--extend") {
                std::fs::remove_file(place.path("config.yml")).unwrap();
            }
            let ran = std::process::Command::new("bash")
                .args([
                    "--norc",
                    "-c",
                    &format!("set -o pipefail; fpath=(functions functions); {example}"),
                ])
                .current_dir(place.path(""))
                .env("PATH", &path)
                .env("HOME", place.path("home"))
                .env("EDITOR", "true")
                .env_remove("VISUAL")
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("GIT_CONFIG_GLOBAL")
                .output()
                .unwrap();
            // a finding, no editor that says goodbye, or open places
            let can_be_one = ["confq lint", "confq lsp"].iter().any(|name| example.contains(name));
            let can_be_one = can_be_one || example == "confq merge compose.yml";
            let is_expected = can_be_one && ran.status.code() == Some(1);
            assert!(
                ran.status.success() || is_expected,
                "{example}\n{}",
                String::from_utf8_lossy(&ran.stderr)
            );
            count += 1;
        }
    }
    assert!(count > 45, "only {count} examples were found");
}

#[cfg(target_os = "linux")]
#[test]
fn only_a_person_at_a_terminal_sees_colours() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::io::Read;
    use std::process::Stdio;
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("trap.yml", "\"a\\e[31mb\": \"\\e[2J\"\n")]);
    let at_terminal = |arguments: &[&str], variable: Option<&str>| {
        let main = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&main).unwrap();
        unlockpt(&main).unwrap();
        let name = ptsname(&main, Vec::new()).unwrap().into_string().unwrap();
        let side = || Stdio::from(std::fs::OpenOptions::new().read(true).write(true).open(&name).unwrap());
        let mut command = place.command(arguments);
        command
            .stdin(side())
            .stdout(side())
            .stderr(side())
            .env("TERM", "xterm-256color");
        command.envs(variable.map(|name| (name, "1")));
        let mut child = command.spawn().unwrap();
        // without this the terminal stays open and reading never ends
        drop(command);
        let mut terminal = std::fs::File::from(main);
        let (mut seen, mut piece) = (Vec::new(), [0; 4096]);
        while let Ok(count @ 1..) = terminal.read(&mut piece) {
            seen.extend_from_slice(&piece[..count]);
        }
        child.wait().unwrap();
        String::from_utf8_lossy(&seen).replace("\r\n", "\n")
    };
    let trial = ["set", "compose.yml", "services.db.image", "mariadb", "-n"];
    let colours = at_terminal(&trial, None);
    assert!(colours.contains("\x1b[90m 10\x1b[0m \x1b[1;31m-\x1b[0m"), "{colours:?}");
    let plain = at_terminal(&trial, Some("NO_COLOR"));
    assert!(
        plain.contains(" 10 -     image: postgres\n 10 +     image: mariadb\n") && !plain.contains('\x1b'),
        "{plain:?}"
    );
    assert!(at_terminal(&trial, Some("CI")).starts_with("--- compose.yml\n+++ compose.yml (changed)\n@@"));
    assert!(at_terminal(&["compose.yml"], Some("CI")).starts_with("services.web.image\tnginx:1.25\n"));
    assert!(at_terminal(&["paths", "compose.yml"], Some("NO_COLOR")).starts_with(" 4 services.web.image"));
    let lint = at_terminal(&["lint", "compose.yml"], Some("NO_COLOR"));
    assert!(
        lint.contains("    8 |       DEBUG: no\n      |              ^^\n1 finding in 1 file\n"),
        "{lint}"
    );
    assert_eq!(
        at_terminal(&["get", "trap.yml:1"], None),
        "\\x1b[2J\n",
        "a value must not change the terminal"
    );
    for arguments in [&["get", "-", "a"][..], &["-"]] {
        assert!(at_terminal(arguments, None).contains("nothing comes from standard input"));
    }
    assert!(at_terminal(&["get", "--help"], None).contains("\x1b[90mUsage:\x1b[0m"));
}

#[test]
fn the_flags_for_json_of_other_programs_lead_to_the_right_one() {
    let place = Workplace::new(&[("a.yml", "a: 1\n"), (".env", "A=1\n")]);
    for (wrong, right) in [
        (&["get", "a.yml", "a", "--json"][..], "get a.yml a --format json"),
        (&["get", "a.yml", "a", "-o", "json"], "get a.yml a --format json"),
        (&["paths", "-ojson", "a.yml"], "paths --format json a.yml"),
        (&["lint", "a.yml", "-o=json"], "lint a.yml --format json"),
        (
            &["validate", "--output", "json", "a.yml"],
            "validate --format json a.yml",
        ),
        (&["log", "a.yml", "--output=json"], "log a.yml --format json"),
        (&["diff", "a.yml", "a.yml", "--json"], "diff a.yml a.yml --format json"),
        (
            &["diff", "a.yml", "a.yml", "-o", "json"],
            "diff a.yml a.yml --format json",
        ),
        (&["set", "a.yml", "a", "2", "--json"], "set a.yml a 2 --format json"),
        (
            &["set", ".env", "-o", "json", "A", "hunter2"],
            "set .env --format json A <value>",
        ),
    ] {
        let ran = place.run(wrong);
        ran.expect(2, "", &["flag: -", &format!("\n\n  tip: did you mean confq {right}\n")]);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    for other in [
        &["get", "a.yml", "a", "-o", "yaml"][..],
        &["why", "a.yml", "a", "--json"],
    ] {
        let ran = place.run(other);
        assert!(ran.code == 2 && !ran.messages.contains("tip:"), "{}", ran.messages);
    }
}
