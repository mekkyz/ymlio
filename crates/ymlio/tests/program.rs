//! The built program from outside: help, mistakes on the command line, the tab key and messages.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

const COMMANDS: &[&str] = &[
    "split",
    "combine",
    "check",
    "get",
    "set",
    "delete",
    "edit",
    "patch",
    "paths",
    "why",
    "log",
    "diff",
    "lint",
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
            help.output.contains("Examples:\n") && help.output.contains(&format!("Usage: ymlio {name}")),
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
        .expect(2, "", &["there is no command gte", "did you mean ymlio help get"]);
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
        &[&front.output, "'ymlio -' reads the file that comes through the pipe"],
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
                "did you mean ymlio split\n",
                "See 'ymlio --help'",
            ],
        ),
        (
            vec!["gte", "compose.yml", "a[0]"],
            vec!["did you mean ymlio get compose.yml 'a[0]'"],
        ),
        (
            vec!["xyz"],
            vec!["unknown command \"xyz\", and there is no file with this name"],
        ),
        (vec!["nothing.yml"], vec!["there is no file nothing.yml"]),
        (
            vec!["join", "a.yml", "b.yml", "-o", "c.yml"],
            vec![
                "there is no command join",
                "did you mean ymlio combine a.yml b.yml -o c.yml\n",
            ],
        ),
        (
            vec!["rm", "compose.yml", "services.x"],
            vec!["did you mean ymlio delete compose.yml services.x\n"],
        ),
        (
            vec!["list", "compose.yml"],
            vec!["did you mean ymlio paths compose.yml\n"],
        ),
        (vec!["view", "compose.yml"], vec!["did you mean ymlio compose.yml\n"]),
        (
            vec!["lint"],
            vec!["FILE is missing", "'ymlio lint .' checks everything"],
        ),
        (
            vec!["compose.yml", "parts/web.txt"],
            vec![
                "only one file can be opened at a time",
                "ymlio diff compose.yml parts/web.txt compares them",
            ],
        ),
        (
            vec!["get", "compose.yml:0"],
            vec!["compose.yml:0 is no line, the first one is 1"],
        ),
        (
            vec!["get", "compose.yml:abc"],
            vec!["abc is no line of compose.yml", "such as compose.yml:14"],
        ),
        (
            vec!["get", "compose.yml:abc:14"],
            vec!["there is no file compose.yml:abc", "did you mean compose.yml\n"],
        ),
        // as in yq, jq, JSONPath and for a folder
        (
            vec!["get", "compose.yml", ".services.web.image"],
            vec!["did you mean ymlio get compose.yml services.web.image\n"],
        ),
        (
            vec!["get", "compose.yml", "services[\"web\"].image"],
            vec!["did you mean ymlio get compose.yml services.web.image\n"],
        ),
        (
            vec!["get", "compose.yml", "$.services.web.ports[0]"],
            vec!["did you mean ymlio get compose.yml 'services.web.ports[0]'\n"],
        ),
        (
            vec!["set", "compose.yml", "services/web/image", "x"],
            vec!["did you mean ymlio set compose.yml services.web.image x\n"],
        ),
        (
            vec!["get", "compose.yml", ".nothing"],
            vec!["must not start with a dot", "in double quotes"],
        ),
        (
            vec!["compose.yml", "services"],
            vec!["one argument too many", "ymlio get compose.yml services"],
        ),
        (vec!["compose.yml", "--what"], vec!["unknown flag: --what"]),
        (
            vec!["get", "compose.yaml", "services"],
            vec!["did you mean ymlio get compose.yml services"],
        ),
        (
            vec!["get", "compose.yml", "web.image"],
            vec![
                "there is nothing at web: the keys are services",
                "did you mean ymlio get compose.yml services.web.image",
            ],
        ),
        (
            vec!["set", "compose.yml", "services.web.image", "x", "--dryrun"],
            vec![
                "unknown flag: --dryrun",
                "did you mean ymlio set compose.yml services.web.image x --dry-run",
            ],
        ),
        (
            vec!["split", "compose.yml", "--ta=services"],
            vec!["did you mean ymlio split compose.yml --at=services"],
        ),
        (
            vec!["split", "compose.yml", "--at", "servces"],
            vec!["did you mean ymlio split compose.yml --at services"],
        ),
        (
            vec!["split", "compose.yml", "--at"],
            vec!["flag needs an argument: --at", "See 'ymlio split --help'"],
        ),
        (vec!["get", "compose.yml"], vec!["PATH is missing", "compose.yml:14"]),
        (
            vec!["split", "compose.yml", "--by", "documnt"],
            vec!["did you mean ymlio split compose.yml --by document"],
        ),
        (
            vec!["diff", "compose.yml", "compose.yml", "--format=jsn"],
            vec!["did you mean ymlio diff compose.yml compose.yml --format=json"],
        ),
        (
            vec!["lint", "compose.yml", "--format", "sarfi"],
            vec!["did you mean ymlio lint compose.yml --format sarif"],
        ),
        (vec!["completion", "bsh"], vec!["did you mean ymlio completion bash"]),
        (
            vec!["check", "compose.yml", "part"],
            vec!["there is no folder part", "did you mean ymlio check compose.yml parts"],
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
            vec!["did you mean ymlio set compose.yml name x --where services.db.image=postgres"],
        ),
        (
            vec!["set", "*.yml", "name", "x", "--where", "services.db.image=postgre"],
            vec![
                "none of the 1 file",
                "did you mean ymlio set '*.yml' name x --where services.db.image=postgres",
            ],
        ),
        (
            vec!["--them", "dark", "compose.yml"],
            vec!["did you mean ymlio --theme dark compose.yml"],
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
            vec!["has no key after the dot", "See 'ymlio get --help'"],
        ),
        (
            vec!["set", "compose.yml", "services.web.image=a b"],
            vec![
                "VALUE is missing",
                "did you mean ymlio set compose.yml services.web.image 'a b'",
            ],
        ),
        (
            vec!["split", "compose.yml", "services"],
            vec![
                "names of parts go behind --only",
                "--at services takes apart what is below it",
            ],
        ),
        (vec!["completion", "tcsh"], vec!["SHELL is one of bash"]),
        (vec!["get", ".", "a"], vec![". is a folder", "name a file in it"]),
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

/// A key, a name or a value with a line break must not look like a line that ymlio has written.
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
        vec!["__complete", "get", "a.yml", ""],
    ] {
        let ran = place.run(&arguments);
        let all = ran.output + &ran.messages;
        if all
            .split(['\n', '\r'])
            .any(|line| line.trim_start().starts_with("FORGED"))
        {
            faked.push(format!("{arguments:?} gives\n{all}"));
        }
    }
    assert!(faked.is_empty(), "{}", faked.join("\n"));
}

#[test]
fn the_tab_key_completes_commands_and_the_keys_of_the_file() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let values = |words: &[&str]| -> Vec<String> {
        let ran = place.run(&[&["__complete"], words].concat());
        ran.expect(0, &ran.output, &[]);
        let lines = ran.output.lines().filter(|line| *line != ":0");
        lines
            .map(|line| line.split('\t').next().unwrap_or_default().to_string())
            .collect()
    };
    assert_eq!(values(&["com"]), ["combine", "completion", "compose.yml"]);
    assert_eq!(
        values(&["get", "compose.yml", "services.w"]),
        [
            "services.web",
            "services.web.environment",
            "services.web.image",
            "services.web.ports"
        ]
    );
    assert_eq!(
        values(&["set", "compose.yml", "services.web.ports["]),
        ["services.web.ports.0", "services.web.ports.1"]
    );
    assert_eq!(
        values(&["split", "compose.yml", "--at", "serv"]),
        ["services", "services.db", "services.web"]
    );
    assert_eq!(values(&["get", "compose.yml", "--doc"]), ["--document"]);
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = place.run(&["completion", shell]);
        assert!(
            script.code == 0 && script.output.contains("YMLIO_COMPLETE") && script.messages.is_empty(),
            "{shell}"
        );
        // zsh loads the file _ymlio at the first tab key, which has to be answered too
        let last = script.output.lines().last().unwrap_or_default();
        assert_eq!(
            last.starts_with("[ \"$funcstack[1]\" = _ymlio ] && "),
            shell == "zsh",
            "{shell}: {last}"
        );
    }
}

#[cfg(unix)]
#[test]
fn bash_completes_the_keys_of_the_file() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let Ok(version) = std::process::Command::new("bash").arg("--version").output() else {
        return;
    };
    assert!(version.status.success());
    let script = "eval \"$(ymlio completion bash)\"; COMP_WORDS=(ymlio get compose.yml services.web.i); COMP_CWORD=3; \
                  COMP_LINE=\"${COMP_WORDS[*]}\"; COMP_POINT=${#COMP_LINE}; COMP_TYPE=9; _ymlio ymlio services.web.i compose.yml; \
                  printf '%s\\n' \"${COMPREPLY[@]}\"";
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_ymlio"));
    let path = format!(
        "{}:{}",
        program.parent().unwrap().display(),
        std::env::var("PATH").unwrap()
    );
    let ran = std::process::Command::new("bash")
        .args(["--norc", "-c", script])
        .current_dir(place.path(""))
        .env("PATH", path)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).trim(),
        "services.web.image",
        "{ran:?}"
    );
}

/// A name from a file or a folder must stay a name after the tab key, and no command.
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

#[cfg(unix)]
#[test]
fn bash_never_runs_a_completed_name() {
    let keys = "services:\n  \"$(touch PWNED)\": 1\nhosts:\n  example.com: 2\n  \"a;touch PWNED;\": 3\n  \"*\": 4\n\
                kind: Pod\nmetadata: {name: \"b;touch PWNED;\"}\n";
    let place = Workplace::new(&[
        ("e.yml", keys),
        ("my file.yml", "a: 1\n"),
        ("x$(touch PWNED).yml", "a: 1\n"),
    ]);
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_ymlio"));
    let path = format!(
        "{}:{}",
        program.parent().unwrap().display(),
        std::env::var("PATH").unwrap()
    );
    // the typed line, the piece of it that bash replaces, and the word that the program has to get
    for (line, piece, expected) in [
        ("ymlio lint x", "x", "x$(touch PWNED).yml"),
        ("ymlio lint my", "my", "my file.yml"),
        ("ymlio lint 'my", "my", "my file.yml"),
        ("ymlio lint \"my", "my", "my file.yml"),
        ("ymlio get e.yml services.", "services.", "services.\"$(touch PWNED)\""),
        ("ymlio get e.yml hosts.ex", "hosts.ex", "hosts.\"example.com\""),
        ("ymlio get e.yml hosts.\"ex", "ex", "hosts.\"example.com\""),
        ("ymlio get e.yml 'hosts.a", "hosts.a", "hosts.\"a;touch PWNED;\""),
        ("ymlio get e.yml kind --document P", "P", "Pod/b;touch PWNED;"),
        ("ymlio split e.yml --at=ho", "ho", "--at=hosts"),
    ] {
        let bash = |script: &str, words: &[&str]| {
            let ran = std::process::Command::new("bash")
                .args(["--norc", "-c", script, "bash"])
                .args(words)
                .current_dir(place.path(""))
                .env("PATH", &path)
                .output()
                .unwrap();
            assert!(ran.stderr.is_empty(), "{line}: {ran:?}");
            String::from_utf8(ran.stdout).unwrap()
        };
        let complete = "eval \"$(ymlio completion bash)\"; COMP_WORDS=(ymlio); COMP_LINE=$1; COMP_POINT=${#COMP_LINE}; \
                        _ymlio ymlio \"$2\" x 2> /dev/null; printf '%s' \"${COMPREPLY[0]}\"";
        let mut completed = line.strip_suffix(piece).unwrap().to_string();
        let quote = completed.chars().rev().find(|letter| "'\"".contains(*letter));
        completed.push_str(&bash(complete, &[line, piece]));
        // what bash does with an open quote
        completed.extend(quote.filter(|quote| !completed.ends_with(*quote)));
        let word = bash("eval \"set -- $1\"; printf '%s' \"${!#}\"", &[&completed]);
        assert_eq!(word, expected, "{line} becomes {completed}");
        assert!(!place.path("PWNED").exists(), "{line}");
    }
}

/// Anybody who opens a pull request can add a file with such a name.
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
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_ymlio"));
    let path = format!(
        "{}:{}",
        program.parent().unwrap().display(),
        std::env::var("PATH").unwrap()
    );
    for (files, exclude, ignore, code, names) in [
        ("**/*.yml", "", "", 1, "a.yml vendor/b.yml"),
        (".", "", "", 1, ".github/ci.yaml a.yml vendor/b.yml"),
        (".", "vendor,.github", "", 1, "a.yml"),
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
    // pre-commit puts the arguments and then the names behind the entry
    let hook = std::fs::read_to_string(project.join(".pre-commit-hooks.yaml")).unwrap();
    assert!(hook.contains("\n  entry: ymlio lint\n  args: [--]\n"), "{hook}");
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
        "b.yml is no usual file and left out",
        "x.yml is no usual file and left out",
    ];
    place.run(&["lint", "*.yml"]).expect(0, "", &notes);
    place
        .run(&["get", "b.yml", "a"])
        .expect(2, "", &["b.yml cannot be read: this is a device and no file"]);
    let ran = place.run(&["lint", "."]);
    ran.expect(
        0,
        "",
        &["note: b.yml, folder, q.yml, r.yml are symbolic links and left out"],
    );
    place.run(&["set", "*.yml", "a", "2"]).expect(0, "", &notes);
    place
        .run(&["diff", "a.yml", "/dev/null"])
        .expect(1, "~ the whole document: {a: 2} -> null\n", &[]);
    place.run(&["combine", "b.yml", "a.yml", "--stdout"]).expect(
        2,
        "",
        &["b.yml cannot be read: this is a device and no file"],
    );
}

#[test]
fn many_templates_are_named_in_one_line() {
    let files: Vec<(String, &str)> = (0..20)
        .map(|number| (format!("t/{number:02}.yaml"), "{{ if .x }}\na: 1\n{{ end }}\n"))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), *text)).collect();
    let place = Workplace::new(&files);
    let note = "20 templates are not checked, because they are no YAML before they have run: \
                t/00.yaml, t/01.yaml, t/02.yaml and 17 more";
    let ran = place.run(&["lint", "t"]);
    ran.expect(0, "", &[note, "no findings in 0 files"]);
    assert_eq!(ran.messages.lines().count(), 2, "{}", ran.messages);
    place.run(&["lint", "t", "--exclude", "0*.yaml,1[0-8].yaml"]).expect(
        0,
        "",
        &["note: t/19.yaml: template, not checked (line 2"],
    );
}

#[test]
fn the_pages_come_from_the_help() {
    let place = Workplace::new(&[("docs/ymlio-get.md", "old")]);
    place
        .run(&["docs", "docs"])
        .expect(0, "", &[&format!("{} pages in docs", COMMANDS.len() + 1)]);
    let front = place.read("docs/ymlio.md");
    for name in COMMANDS {
        let page = place.read(&format!("docs/ymlio-{name}.md"));
        assert!(
            page.starts_with(&format!("# ymlio {name}\n")) && page.contains("## Examples\n\n```sh\nymlio ")
                || *name == "completion"
        );
        assert!(
            page.matches("```").count().is_multiple_of(2) && front.contains(&format!("(ymlio-{name}.md)")),
            "{name}"
        );
    }
    assert!(place.read("docs/ymlio-split.md").contains("--dry-run"));
    let before = place.all();
    place.run(&["docs", "docs"]).expect(0, "", &[]);
    assert_eq!(place.all(), before);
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

/// Runs every example of every help text as it stands there. Other programs are small stand-ins.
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
            "case $1 in show) cat compose.yml;; *) PATH=${PATH#*:} exec git \"$@\";; esac",
        ),
        ("code", "test \"$1\" = --wait && test -f \"$2\""),
    ];
    let files = [
        ("compose.yml", COMPOSE),
        ("compose.new.yml", COMPOSE),
        ("app.yml", "a: 1\n"),
        ("database.yml", "production: {port: 1}\n"),
        ("notes.txt", "x\n"),
        ("new.yml", "n: 1\n"),
        ("conf/app.yml", "a: 1\n"),
        ("k8s/pod.yml", "kind: Deployment\nspec: {replicas: 1, x: 1}\n"),
        ("deployment.yml", "metadata: {name: web}\n"),
        (
            "k8s.yml",
            "kind: Pod\nmetadata: {name: a, namespace: x}\n---\nkind: Pod\nmetadata: {name: b}\n",
        ),
        (
            "all.yml",
            "app.yml:\n  a: 1\ndatabase.yml:\n  production: {port: 1}\nnotes.txt:\n  __RAW: |\n    x\n",
        ),
        ("patch.json", "[{\"op\": \"remove\", \"path\": \"/services/db\"}]"),
        ("home/.config/fish/completions/x", ""),
        ("functions/x", ""),
    ];
    let tools = Workplace::new(&[]);
    symlink(env!("CARGO_BIN_EXE_ymlio"), tools.path("ymlio")).unwrap();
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
            // an explanation stands behind at least three spaces
            let example = line.trim().split("   ").next().unwrap();
            let place = Workplace::new(&files);
            place.run(&["split", "all.yml", "-o", "parts"]).expect(0, "", &[]);
            place
                .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
                .expect(0, "", &[]);
            // the settings of a repository around this folder must not change
            let made = std::process::Command::new("sh")
                .args(["-c", "git init -q && git add -A && git commit -q -m first"])
                .envs(["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].map(|name| (name, "test")))
                .envs(["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"].map(|name| (name, "test@example.org")))
                .current_dir(place.path(""))
                .status();
            assert!(made.unwrap().success());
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
                .output()
                .unwrap();
            let is_finding = example.contains("ymlio lint") && ran.status.code() == Some(1);
            assert!(
                ran.status.success() || is_finding,
                "{example}\n{}",
                String::from_utf8_lossy(&ran.stderr)
            );
            count += 1;
        }
    }
    assert!(count > 45, "only {count} examples were found");
}

/// What a person sees at a terminal. Nobody else gets colours or line numbers.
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
