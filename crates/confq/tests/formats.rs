//! Each command in each format, and `--language` for a pipe.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const YAML: &str = "name: shop\nserver:\n  port: 80 # main\n";
const JSON: &str = "{\n  \"name\": \"shop\",\n  \"server\": {\n    \"port\": 80\n  }\n}\n";
const TOML: &str = "name = \"shop\"\n\n[server]\nport = 80 # main\n";
const HCL: &str = "name = \"shop\"\n\nserver {\n  port = 80 # main\n}\n";
const ENV: &str = "# main\nPORT=80\nPASSWORD=geheim1\n";
const INI: &str = "name = shop\n\n[server]\nport = 80\n";

/// The column of the page, a file and the path of its port.
const FORMATS: [(&str, &str, &str, &str); 6] = [
    ("YAML", "a.yml", YAML, "server.port"),
    ("JSON", "a.json", JSON, "server.port"),
    ("TOML", "a.toml", TOML, "server.port"),
    ("HCL", "a.tf", HCL, "server.port"),
    ("`.env`", ".env", ENV, "PORT"),
    ("INI", "a.ini", INI, "server.port"),
];

/// The rows about more than the exit code.
const WITH_MAP: &str = "`set` with a whole map as JSON";
const WITH_ONE: &str = "`merge` with a conflict in one file";
const WITH_THREE: &str = "`merge` with three files";

const SCHEMA: &str = "{\"type\": \"object\"}\n";
const PATCH: &str = "[{\"op\": \"test\", \"path\": \"/server/port\", \"value\": 80}]\n";

fn table() -> Vec<Vec<String>> {
    let page = include_str!("../../../docs/formats.md");
    let rows = page
        .lines()
        .filter(|line| line.starts_with('|') && !line.starts_with("|---"));
    let cells = |line: &str| {
        line.trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect()
    };
    rows.map(cells).collect()
}

/// A call of the command that works in YAML.
fn call(command: &str, (_, name, _, path): (&str, &str, &str, &str)) -> Vec<String> {
    let other = format!("other/{name}");
    let words = match command {
        "get" | "paths" | "edit" | "why" => vec![command, name, path],
        "set" => vec![command, name, path, "81"],
        "delete" => vec![command, name, path],
        "rename" => vec![command, name, path, "listen"],
        "sort" if path.contains('.') => vec![command, name, "server"],
        "sort" => vec![command, name, ""],
        "move" => vec![command, name, path, "port"],
        "diff" => vec![command, name, &other],
        "log" => vec![command, name, path],
        "lint" => vec![command, name],
        "validate" => vec![command, name, "--schema", "schema.json"],
        "patch" => vec![command, name, "patch.json", "--dry-run"],
        "split" => vec![command, name, "--stdout"],
        "check" => vec![command, name, "parts"],
        "combine" => vec![command, name, "--stdout"],
        "combine --into" => vec!["combine", "parts", "--into", name, "--dry-run"],
        "combine --extend" => vec!["combine", "new.yml", "-o", name, "--extend"],
        _ => vec![command],
    };
    words.into_iter().map(String::from).collect()
}

#[test]
fn the_table_is_true() {
    let table = table();
    let heads: Vec<&str> = FORMATS.iter().map(|format| format.0).collect();
    assert_eq!(table[0][1..], heads);
    let mut seen = Vec::new();
    for row in table[1..].iter().filter(|row| !row[0].contains(" with ")) {
        for command in row[0].split(", ").map(|command| command.trim_matches('`')) {
            seen.push(command.to_string());
            for (format, cell) in FORMATS.into_iter().zip(&row[1..]) {
                let (_, name, text, _) = format;
                let other = format!("other/{name}");
                let mut place = Workplace::new(&[
                    (name, text),
                    (&other, text),
                    ("schema.json", SCHEMA),
                    ("patch.json", PATCH),
                    ("new.yml", "a: 1\n"),
                ]);
                place.set("EDITOR", "true");
                if command == "log" {
                    for words in [vec!["init", "-q"], vec!["add", "."], vec!["commit", "-qm", "all"]] {
                        let user = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
                        let ran = place.command_of("git", &[&user[..], &words].concat()).output().unwrap();
                        assert!(ran.status.success(), "{ran:?}");
                    }
                }
                if matches!(command, "check" | "combine --into") {
                    let ran = place.run(&["split", name, "-o", "parts"]);
                    assert_eq!(ran.code == 0, cell == "yes", "{command} {name}: {}", ran.messages);
                    std::fs::create_dir_all(place.path("parts")).unwrap();
                }
                let words = call(command, format);
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                let ran = place.run(&words);
                assert!(cell == "yes" || cell == "no", "{command} {name}: {cell}");
                let expected = if cell == "yes" { 0 } else { 2 };
                assert_eq!(ran.code, expected, "{words:?}: {}{}", ran.output, ran.messages);
                if cell == "no" {
                    assert!(ran.messages.contains("this is "), "{words:?}: {}", ran.messages);
                    assert_eq!(place.read(name), text);
                }
            }
        }
    }
    for command in [
        "get", "set", "sort", "move", "combine", "validate", "log", "edit", "why",
    ] {
        assert!(
            seen.iter().any(|one| one == command),
            "{command} is missing on the page"
        );
    }
}

#[test]
fn the_row_about_maps_is_true() {
    let table = table();
    let row = table.iter().find(|row| row[0] == WITH_MAP).unwrap();
    for ((_, name, text, path), cell) in FORMATS.into_iter().zip(&row[1..]) {
        let place = Workplace::new(&[(name, text)]);
        let map = path.split('.').next().unwrap();
        let ran = place.run(&["set", name, map, "{\"port\": 81, \"new\": {\"a\": [1, 2]}}"]);
        let found = place.run(&["get", name, &format!("{map}.new.a[1]")]);
        let is_there = ran.code == 0 && found.output == "2\n";
        assert_eq!(is_there, cell == "yes", "{name}: {}{}", ran.messages, found.messages);
    }
}

#[test]
fn the_rows_about_merge_are_true() {
    let table = table();
    let row = |name: &str| table.iter().find(|row| row[0] == name).unwrap()[1..].to_vec();
    // two values on neighbouring lines
    let texts = [
        ("a:\n", "  x: 1\n  y: 1\n", ""),
        ("{\n", "  \"x\": 1,\n  \"y\": 1,\n", "  \"z\": 1\n}\n"),
        ("[a]\n", "x = 1\ny = 1\n", ""),
        ("a {\n", "  x = 1\n  y = 1\n", "}\n"),
        ("", "X=1\nY=1\n", ""),
        ("[a]\n", "x = 1\ny = 1\n", ""),
    ];
    let (one, three) = (row(WITH_ONE), row(WITH_THREE));
    for (((_, name, _, _), (start, base, end)), (one, three)) in
        FORMATS.into_iter().zip(texts).zip(one.iter().zip(three))
    {
        let theirs = base.replacen('1', "2", 1);
        let (first, second) = base.split_once('\n').unwrap();
        let ours = format!("{first}\n{}", second.replace('1', "2"));
        let whole = |middle: &str| format!("{start}{middle}{end}");
        let both = whole(&base.replace('1', "2"));
        let folders = ["base", "ours", "theirs"].map(|folder| format!("{folder}/{name}"));
        let [in_base, in_ours, in_theirs] = folders.each_ref().map(String::as_str);
        let place = Workplace::new(&[
            (in_base, &whole(base)),
            (in_ours, &whole(&ours)),
            (in_theirs, &whole(&theirs)),
        ]);
        let ran = place.run(&["merge", in_base, in_ours, in_theirs]);
        match three.as_str() {
            "yes" => ran.expect(0, &both, &[]),
            "only lines" => ran.says(1, &["a conflict is left"]),
            other => panic!("{name}: {other}"),
        };
        let git = |words: &[&str]| {
            let user = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
            place.command_of("git", &[&user, words].concat()).output().unwrap();
        };
        git(&["init", "-q", "-b", "ours"]);
        // on Windows, git would change the line breaks
        git(&["config", "core.autocrlf", "false"]);
        for (step, text) in [
            (&["add", "."][..], base),
            (&["checkout", "-q", "-b", "theirs"], &theirs),
            (&["checkout", "-q", "ours"], &ours),
        ] {
            git(step);
            place.write(name, &whole(text));
            git(&["add", name]);
            git(&["commit", "-qm", "all"]);
        }
        git(&["merge", "-q", "theirs"]);
        let marked = place.read(name);
        assert!(marked.contains("<<<<<<<"), "{marked}");
        let ran = place.run(&["merge", name]);
        match one.as_str() {
            "yes" => {
                ran.says(0, &[]);
                assert_eq!(place.read(name), both);
            }
            "no" => {
                ran.says(2, &["this is "]);
                assert_eq!(place.read(name), marked);
            }
            other => panic!("{name}: {other}"),
        }
    }
}

#[test]
fn a_pipe_has_the_language_that_is_given() {
    let place = Workplace::new(&[]);
    for (text, words, path, changed) in [
        (YAML, "yaml yml .yml YAML", "server.port", "  port: 81 # main\n"),
        (JSON, "json jsonc json5", "server.port", "    \"port\": 81\n"),
        (TOML, "toml", "server.port", "[server]\nport = 81 # main\n"),
        (
            HCL,
            "hcl tf terraform tofu nomad",
            "server.port",
            "  port = 81 # main\n",
        ),
        ("port = 80\n", "tfvars", "port", "port = 81\n"),
        (ENV, "env dotenv .env", "PORT", "PORT=81\n"),
        (INI, "ini", "server.port", "[server]\nport = 81\n"),
        (
            "[http]\n\tport = 80\n",
            "gitconfig gitmodules",
            "http.port",
            "\tport = 81\n",
        ),
        ("//a/:_authToken=geheim1\nport=80\n", "npmrc", "port", "port=81\n"),
        ("{\"port\": 80}\n", "jsonl ndjson", "port", "{\"port\": 81}\n"),
        (
            "---\nport: 80\n---\n# Page\n",
            "md markdown",
            "port",
            "port: 81\n---\n# Page\n",
        ),
    ] {
        for word in words.split(' ') {
            place
                .run_with(text, &["get", "-", path, "--language", word])
                .expect(0, "80\n", &[]);
            let ran = place.run_with(text, &["set", "-", path, "81", &format!("--language={word}")]);
            ran.says(0, &[]);
            assert!(ran.output.contains(changed), "{word}: {}", ran.output);
            place
                .run_with(text, &["lint", "-", "--language", word])
                .says(0, &["no findings in 1 file"]);
        }
    }
}

#[test]
fn every_command_that_reads_a_pipe_takes_the_language() {
    let other = TOML.replace("80", "81");
    let place = Workplace::new(&[("a.toml", TOML), ("b.toml", &other), ("patch.json", PATCH)]);
    let toml = |words: &[&str]| place.run_with(TOML, &[words, &["--language", "toml"]].concat());
    toml(&["-"]).expect(0, "name\tshop\nserver.port\t80\n", &[]);
    toml(&["get", "-:4"]).expect(0, "80\n", &[]);
    toml(&["paths", "-", "server"]).expect(0, "server.port\t80\n", &[]);
    toml(&["delete", "-", "server"]).expect(0, "name = \"shop\"\n", &[]);
    toml(&["rename", "-", "server", "web"]).expect(0, &TOML.replace("server", "web"), &[]);
    toml(&["sort", "-", ""]).expect(0, TOML, &[]);
    toml(&["diff", "-", "a.toml"]).says(0, &["no difference"]);
    toml(&["diff", "b.toml", "-"]).expect(1, "~ server.port: 81 -> 80\n", &[]);
    for words in [
        vec!["move", "-", "server.port", "port"],
        vec!["patch", "-", "patch.json"],
        vec!["why", "-", "name"],
        vec!["split", "-", "--stdout"],
        vec!["check", "-"],
        vec!["validate", "-"],
    ] {
        let ran = toml(&words);
        ran.expect(2, "", &["standard input: this is TOML, and only get, paths, set"]);
    }
}

/// `<(command)` of a shell is a file such as `/dev/fd/63`.
#[cfg(unix)]
#[test]
fn a_pipe_of_the_shell_has_the_language_too() {
    let place = Workplace::new(&[]);
    for name in ["/dev/stdin", "/dev/fd/0"] {
        place
            .run_with(TOML, &["get", name, "server.port", "--language", "toml"])
            .expect(0, "80\n", &[]);
    }
    let words = ["diff", "/dev/stdin", "/dev/stdin", "--language", "env"];
    assert!(!place.run_with(ENV, &words).output.contains("geheim"));
}

#[test]
fn no_message_shows_a_value_of_a_pipe_with_passwords() {
    let place = Workplace::new(&[("new.env", "PORT=80\nPASSWORD=geheim2\n")]);
    for words in [
        vec!["-"],
        vec!["paths", "-"],
        vec!["get", "-", "PASSWRD"],
        vec!["get", "-", "PASSWORD", "--where", "PASSWORD=geheim2"],
        vec!["set", "-", "PASSWORD", "geheim2", "--dry-run"],
        vec!["set", "-", "PASSWORD", "geheim2", "--dry-run", "--format", "json"],
        vec!["set", "-", "PASSWRD", "geheim2"],
        vec!["set", "-", "PASSWORD", "--geheim2"],
        vec!["set", "-", "PASSWORD", "geheim2", "geheim2"],
        vec!["delete", "-", "PASSWRD"],
        vec!["rename", "-", "PASSWRD", "SECRET"],
        vec!["diff", "-", "new.env"],
        vec!["diff", "new.env", "-", "--format", "json"],
        vec!["lint", "-", "--format", "json"],
    ] {
        let ran = place.run_with(ENV, &[&words[..], &["--language", "env"]].concat());
        let (output, messages) = (ran.output, ran.messages);
        assert!(
            !output.contains("geheim") && !messages.contains("geheim"),
            "{words:?}: {output}{messages}"
        );
        let first = place.run_with(ENV, &[&words[..1], &["--language=env"], &words[1..]].concat());
        assert!(!first.messages.contains("geheim"), "{words:?}: {}", first.messages);
    }
}

#[test]
fn a_mistyped_language_shows_no_value_either() {
    let place = Workplace::new(&[]);
    for flag in ["--language=evn", "--language=.enw", "--languge=env", "--lang=env"] {
        let ran = place.run_with(ENV, &["set", "-", "PASSWORD", "geheim2", flag]);
        ran.says(2, &["--lang"]);
        assert!(!ran.messages.contains("geheim"), "{flag}: {}", ran.messages);
    }
}

#[test]
fn a_tip_repeats_the_language() {
    let place = Workplace::new(&[]);
    place
        .run_with(
            "[a]\nb = 'x\\ny'\nc = \"x\\ny\"\n",
            &["get", "-", "a[*]", "--language", "toml"],
        )
        .says(2, &["confq paths - 'a[*]' --language toml"]);
}

#[test]
fn a_language_that_says_nothing_is_wrong_use() {
    let place = Workplace::new(&[("a.toml", TOML), ("patch.json", PATCH)]);
    let only = "--language is only for standard input, the name of a file says what it is";
    let known = "--language is one of yaml, json, jsonc, json5, jsonl, toml, hcl, tf, tfvars, env, ini, gitconfig, markdown, not ";
    for (words, message) in [
        (vec!["get", "a.toml", "name", "--language", "toml"], only),
        (vec!["a.toml", "--language", "toml"], only),
        (vec!["set", "a.toml", "name", "-", "--language", "toml"], only),
        (vec!["lint", ".", "--language", "toml"], only),
        (vec!["patch", "a.toml", "-", "--language", "json"], only),
        (vec!["get", "-", "name", "--language", "docker"], known),
        (vec!["-", "--language", "docker"], known),
        (vec!["get", "-", "name", "--language", ""], known),
        (vec!["edit", "-", "--language", "toml"], "unknown flag: --language"),
        (
            vec!["get", "-", "name", "--language"],
            "flag needs an argument: --language",
        ),
    ] {
        place.run_with(TOML, &words).expect(2, "", &[message]);
    }
    place
        .run_with(TOML, &["get", "-", "name", "--language", "tml"])
        .says(2, &["did you mean confq get - name --language toml\n"]);
}

#[test]
fn a_note_names_the_languages_that_fit_a_pipe() {
    let place = Workplace::new(&[]);
    let note = |words: &str, word: &str| {
        format!(
            "note: standard input is read as YAML, but this looks like {words}. Say what it is, as in --language {word}\n"
        )
    };
    for (text, words, word) in [
        (TOML, "TOML or an INI file", "toml"),
        (HCL, "HCL", "hcl"),
        (ENV, "a .env file or an INI file", "env"),
        ("[server]\nport = 80 81\n", "an INI file", "ini"),
        ("A=1\nB=2\n", "TOML, a .env file or an INI file", "toml"),
    ] {
        for command in [vec!["paths", "-"], vec!["get", "-", "x"], vec!["lint", "-"]] {
            let ran = place.run_with(text, &command);
            let found = ran.messages.matches(&note(words, word)).count();
            assert_eq!(found, 1, "{command:?}: {}", ran.messages);
            let ran = place.run_with(text, &[&command[..], &["--language", "yaml"]].concat());
            assert!(!ran.messages.contains("this looks like"), "{}", ran.messages);
        }
    }
    for text in [
        YAML,
        JSON,
        "[1, 2]\n",
        "- a=b\n- c\n",
        "a: b=c\n",
        "text\n",
        "[INFO] started a=1\n[INFO] port 80\n",
        "<svg width=\"1\">\n</svg>\n",
        "a = b\nthis is a sentence\n",
        "",
        "{{ x }}\n",
    ] {
        for command in ["paths", "lint"] {
            let ran = place.run_with(text, &[command, "-"]);
            assert!(!ran.messages.contains("this looks like"), "{text}: {}", ran.messages);
        }
    }
}

#[test]
fn the_tab_key_knows_the_languages() {
    let place = Workplace::new(&[]);
    for words in [
        ["__complete", "get", "-", "--language", "t"],
        ["__complete", "", "", "", ""],
    ] {
        let ran = place.run(&words);
        if words[1] == "get" {
            assert_eq!(ran.output, "toml\t\ntf\t\ntfvars\t\n:0\n");
        }
    }
}

/// The repairs are for YAML and JSON, and a line of another language can look like a mistake in YAML.
#[test]
fn no_other_language_gets_a_repair_for_yaml() {
    let files = [
        ("x.toml", "# x\n[server\nport = 80\n"),
        ("x.tf", "# x\n[server\nport = 80\n"),
        ("x.ini", "# x\n[server\nport = 80\n"),
        (".env", "# x\n[server\nPORT=80\n"),
    ];
    let place = Workplace::new(&files);
    for (name, text) in files {
        let run = place.run(&["lint", name, "--repair"]);
        assert!(!run.messages.contains("# before it"), "{name}: {}", run.messages);
        assert_eq!(place.read(name), text, "{name}: {}", run.messages);
    }
}
