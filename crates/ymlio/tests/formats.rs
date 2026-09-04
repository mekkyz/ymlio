//! Each command in each format.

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
        "merge" => vec![command, name, name, name],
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
    for row in &table[1..] {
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
        "get", "set", "sort", "move", "merge", "combine", "validate", "log", "edit", "why",
    ] {
        assert!(
            seen.iter().any(|one| one == command),
            "{command} is missing on the page"
        );
    }
}
