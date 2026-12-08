//! The tab key in a shell.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

#[test]
fn the_tab_key_completes_commands_and_the_keys_of_the_file() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let values = |words: &[&str]| -> Vec<String> {
        let ran = place.run(&[&["__complete"], words].concat());
        ran.says(0, &[]);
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
        values(&["rename", "compose.yml", "services.d"]),
        values(&["get", "compose.yml", "services.d"])
    );
    assert_eq!(
        values(&["split", "compose.yml", "--at", "serv"]),
        ["services", "services.db", "services.web"]
    );
    assert_eq!(values(&["get", "compose.yml", "--doc"]), ["--document"]);
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = place.run(&["completion", shell]);
        assert!(
            script.code == 0 && script.output.contains("CONFQ_COMPLETE") && script.messages.is_empty(),
            "{shell}"
        );
        // zsh loads the script at the first tab key, and that one needs an answer too
        let last = script.output.lines().last().unwrap_or_default();
        assert_eq!(
            last.starts_with("[ \"$funcstack[1]\" = _confq ] && "),
            shell == "zsh",
            "{shell}: {last}"
        );
    }
}

/// The name of a key or a file can look like a command.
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
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_confq"));
    let path = format!(
        "{}:{}",
        program.parent().unwrap().display(),
        std::env::var("PATH").unwrap()
    );
    // the typed line, the piece that bash replaces, and the word that the program has to get
    for (line, piece, expected) in [
        ("confq lint x", "x", "x$(touch PWNED).yml"),
        ("confq lint my", "my", "my file.yml"),
        ("confq lint 'my", "my", "my file.yml"),
        ("confq lint \"my", "my", "my file.yml"),
        ("confq get e.yml services.", "services.", "services.\"$(touch PWNED)\""),
        ("confq get e.yml hosts.ex", "hosts.ex", "hosts.\"example.com\""),
        ("confq get e.yml hosts.\"ex", "ex", "hosts.\"example.com\""),
        ("confq get e.yml 'hosts.a", "hosts.a", "hosts.\"a;touch PWNED;\""),
        ("confq get e.yml kind --document P", "P", "Pod/b;touch PWNED;"),
        ("confq split e.yml --at=ho", "ho", "--at=hosts"),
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
        let complete = "eval \"$(confq completion bash)\"; COMP_WORDS=(confq); COMP_LINE=$1; COMP_POINT=${#COMP_LINE}; \
                        _confq confq \"$2\" x 2> /dev/null; printf '%s' \"${COMPREPLY[0]}\"";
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

/// Before Enter, nothing in the line may write a file or start a program.
#[test]
fn the_tab_key_of_powershell_never_runs_the_line() {
    let place = Workplace::new(&[("a.yml", "services: {web: 1}\n"), ("old.yml", "a: 1\n")]);
    let script = place.run(&["completion", "powershell"]).output;
    assert!(!script.contains("Invoke-Expression"), "{script}");
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_confq"));
    let path = std::env::var_os("PATH").unwrap();
    let folders = std::iter::once(program.parent().unwrap().to_path_buf()).chain(std::env::split_paths(&path));
    let lines = [
        ("confq get a.yml services > old.yml --p", "--path"),
        ("confq lint $(Set-Content PWNED 1; 'a.yml') --f", "--format"),
        ("Get-Date; confq get a.yml serv", "services"),
        ("confq get a.yml 'services.w", "services.web"),
    ];
    let press = "foreach ($line in $env:LINES_TO_TRY -split '\\|') {
        $found = TabExpansion2 $line $line.Length
        $found.CompletionMatches[0].CompletionText + \" [$env:CONFQ_COMPLETE]\"
    }";
    let ran = std::process::Command::new("pwsh")
        .args(["-NoProfile", "-Command", &format!("{script}\n{press}")])
        .current_dir(place.path(""))
        .env("PATH", std::env::join_paths(folders).unwrap())
        .env("LINES_TO_TRY", lines.map(|(line, _)| line).join("|"))
        .output();
    let Ok(ran) = ran else {
        let message = "not tested, PowerShell is not installed";
        assert!(std::env::var_os("GITHUB_ACTIONS").is_none(), "{message}");
        eprintln!("{message}");
        return;
    };
    let answer = String::from_utf8_lossy(&ran.stdout);
    let expected = lines.map(|(_, word)| format!("{word} []"));
    assert_eq!(answer.lines().collect::<Vec<_>>(), expected, "{ran:?}");
    assert!(!place.path("PWNED").exists());
    assert_eq!(place.read("old.yml"), "a: 1\n");
}
