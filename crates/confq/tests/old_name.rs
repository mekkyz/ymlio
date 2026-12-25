//! The command `ymlio`, which works in every 1.x and names itself in its messages.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Ran, Workplace};

const FILES: &[(&str, &str)] = &[
    ("compose.yml", COMPOSE),
    ("broken.yml", "a: [1\nb: 2\n"),
    ("twice.yml", "a: 1\na: 2\n"),
    ("parts/web.yml", "image: nginx\n"),
    ("words.yml", "a: no\n"),
    ("Cargo.toml", "[package]\nname = 'shop'\n"),
    ("conflict.yml", "<<<<<<< ours\na: 1\n=======\na: 2\n>>>>>>> theirs\n"),
    ("confq.yml", "confq: {confq.dev: no}\n"),
    ("main.tf", "a {\n  x = 1\n}\n"),
    (".env", "A=1\nB=2\n"),
    ("app.ini", "[a]\nx = 1\n"),
    ("block.yml", "b: >\n  one\nd: 1\nl: [1]\n\n  # c\n"),
    (
        "k8s.yml",
        "apiVersion: v1\nkind: Service\nmetadata: {name: web}\nspec: {prots: []}\n",
    ),
];

/// Runs one command under both names, each in a folder of its own.
fn both(arguments: &[&str]) -> [Ran; 2] {
    [env!("CARGO_BIN_EXE_ymlio"), env!("CARGO_BIN_EXE_confq")].map(|program| {
        let place = Workplace::new(FILES);
        let mut ran = place.finish(place.command_of(program, arguments).output().unwrap());
        for (name, content) in place.all() {
            ran.output.push_str(&format!("{name}\n{content}\n"));
        }
        ran
    })
}

#[test]
fn both_commands_do_the_same_and_say_their_own_name() {
    let calls: &[&[&str]] = &[
        &["version"],
        &["--help"],
        &["help", "lsp"],
        &["help", "lint"],
        &["help", "nothing"],
        &["set"],
        &["set", "compose.yml", "services.wbe.image", "x"],
        &["set", "compose.yml", "services.web.new.key", "x"],
        &["set", "compose.yml", "services.web.image", "nginx:1.29"],
        &["get", "compose.yml", "services[*].image", "--format", "json"],
        &["get", "compose.yml", "services.wbe", "--format", "json"],
        &["get", "compose.yml", ".services[]"],
        &["why", "compose.yml", "services[*]"],
        &["delete", "twice.yml", "a"],
        &["delete", "compose.yml", "services.db"],
        &["delete", "block.yml", "d", "l"],
        &["move", "block.yml", "l[0]", "x"],
        &["split", "compose.yml", "--at", "services", "-o", "services"],
        &["combine", "parts", "-o", "compose.yml"],
        &["check", "compose.yml", "parts", "--at", "services"],
        &["lint", "."],
        &["lint", "compose.yml", "--format", "sarif"],
        &["lint", "compose.yml", "--format", "gitlab"],
        &["validate", "k8s.yml"],
        &["validate", "k8s.yml", "--format", "json"],
        &["lint", "words.yml", "--format", "json"],
        &["merge", "conflict.yml"],
        &["get", "conflict.yml", "a"],
        &["merge", "Cargo.toml", "Cargo.toml", "Cargo.toml"],
        &["set", "Cargo.toml", "package.nmae", "x"],
        &["set", "main.tf", "a.y.z", "1"],
        &["sort", "main.tf", "a"],
        &["set", "main.tf", "a", "1"],
        &["set", ".env", "A", "1\n2"],
        &["move", ".env", "A", "C"],
        &["get", "app.ini", "a.y"],
        &["edit", "app.ini"],
        &["get", "-", "a", "--language", "tomll"],
        &["rename", "compose.yml", "services.web", "a.b"],
        &["completion", "bash"],
        &["completion", "zsh"],
        &["completion", "fish"],
        &["completion", "powershell"],
        &["__complete", "get", "compose.yml", "ser"],
        &["lsp", "x"],
        &["compose.yml"],
        &[],
    ];
    for call in calls {
        let [old, new] = both(call);
        assert_eq!(old.code, new.code, "{call:?}");
        // the names that never change, and those of files
        let with_old_name = |text: &str| {
            let text = ["confq.yml", "confq.dev", "mekkyz/confq", "confq:"]
                .iter()
                .fold(text.to_string(), |text, name| {
                    text.replace(name, &name.replace("confq", "\0"))
                });
            text.replace("confq", "ymlio")
                .replace("CONFQ", "YMLIO")
                .replace('\0', "confq")
        };
        // the comment has one name in every page
        let is_help = call.first().is_some_and(|word| *word == "help");
        let same_comment = |text: &str| {
            if is_help {
                text.replace("ymlio: ignore", "confq: ignore")
            } else {
                text.into()
            }
        };
        // only the first page tells about the new name
        let without_line = |text: &str| {
            text.replace(
                "\nSince version 1.4, ymlio is called confq. The command ymlio keeps working.\n",
                "",
            )
        };
        let is_first_page = call.is_empty() || *call == ["--help"];
        let told = format!("{}{}", old.output, old.messages).contains("is called confq");
        assert_eq!(told, is_first_page, "{call:?}");
        assert_eq!(
            without_line(&same_comment(&old.output)),
            with_old_name(&new.output),
            "{call:?}"
        );
        assert_eq!(without_line(&old.messages), with_old_name(&new.messages), "{call:?}");
    }
}

/// The words of a file stay, also if one of them is the name of the program.
#[test]
fn a_corrected_command_keeps_the_words_that_were_typed() {
    let place = Workplace::new(FILES);
    let program = env!("CARGO_BIN_EXE_ymlio");
    let ran = place.finish(
        place
            .command_of(program, &["get", "confq.yml", "confg"])
            .output()
            .unwrap(),
    );
    ran.expect(2, "", &["did you mean ymlio get confq.yml confq"]);
}

/// Scripts of version 1.3 stand in files of people, and ask in this way.
#[cfg(unix)]
#[test]
fn a_completion_script_of_an_older_version_gets_an_answer() {
    let place = Workplace::new(FILES);
    // pnpm starts both commands under the name confq
    for program in [env!("CARGO_BIN_EXE_ymlio"), env!("CARGO_BIN_EXE_confq")] {
        let mut command = place.command_of(program, &["--", "ymlio"]);
        let line = "ymlio get compose.yml serv";
        command.envs([
            ("YMLIO_COMPLETE", "bash"),
            ("_YMLIO_LINE", line),
            ("_YMLIO_PIECE", "serv"),
        ]);
        let ran = place.finish(command.output().unwrap());
        assert!(ran.output.lines().any(|line| line == "services"), "{}", ran.output);
    }
}
