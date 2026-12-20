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

#[test]
fn mistakes_come_with_the_whole_corrected_command() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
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
        (vec!["get"], vec!["FILE is missing"]),
        (
            vec!["get", "compose.yml", "a", "b"],
            vec!["\"b\" is one argument too many"],
        ),
        (
            vec!["get", "compose.yml", "a..b"],
            vec!["has no key after the dot", "See 'ymlio get --help'"],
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
    assert_eq!(values(&["com"]), ["combine", "completion"]);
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
    let script = "source <(ymlio completion bash); COMP_WORDS=(ymlio get compose.yml services.web.i); COMP_CWORD=3; \
                  COMP_LINE=\"${COMP_WORDS[*]}\"; COMP_POINT=${#COMP_LINE}; COMP_TYPE=9; _clap_complete_ymlio ymlio services.web.i compose.yml; \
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
