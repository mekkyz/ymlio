//! Runs every command of the pages and compares the output. With `CONFQ_RENEW=1` the real output is written into the pages.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test may panic"
)]

mod workplace;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use workplace::Workplace;

/// The folder of the whole project.
fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Instructions for AI agents. The folder has the name of the skill, so that they find it.
const SKILL: &str = "skills/confq/SKILL.md";

fn is_renewing() -> bool {
    std::env::var_os("CONFQ_RENEW").is_some()
}

/// All pages with commands or links, by their path in the project.
fn pages() -> BTreeMap<String, String> {
    let mut names: Vec<String> = ["README.md", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md"]
        .map(String::from)
        .to_vec();
    names.extend(
        [
            "packaging/README.md",
            "playground/README.md",
            "website/README.md",
            SKILL,
            // it names the version too
            "pyproject.toml",
        ]
        .map(String::from),
    );
    for folder in ["docs", "docs/commands"] {
        for entry in fs::read_dir(project().join(folder)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".md") {
                names.push(format!("{folder}/{name}"));
            }
        }
    }
    let read = |name: String| (name.clone(), fs::read_to_string(project().join(name)).unwrap());
    names.into_iter().map(read).collect()
}

/// A piece of a page: text, or a block between two lines with three backticks.
struct Piece {
    language: Option<String>,
    /// The line above the block, if it is a comment.
    mark: String,
    text: String,
}

fn pieces(page: &str) -> Vec<Piece> {
    let mut pieces = vec![Piece {
        language: None,
        mark: String::new(),
        text: String::new(),
    }];
    let mut last_line = "";
    for line in page.split_inclusive('\n') {
        let open = pieces.last_mut().unwrap();
        let fence = line.trim().strip_prefix("```");
        match (fence, &open.language) {
            (Some(language), None) => {
                open.text.push_str(line);
                let mark = last_line.trim().to_owned();
                pieces.push(Piece {
                    language: Some(language.to_owned()),
                    mark: if mark.starts_with("<!--") { mark } else { String::new() },
                    text: String::new(),
                });
            }
            (Some(_), Some(_)) => pieces.push(Piece {
                language: None,
                mark: String::new(),
                text: line.to_owned(),
            }),
            _ => open.text.push_str(line),
        }
        last_line = line;
    }
    pieces
}

/// What is between `<!-- KEY: ` and ` -->`.
fn marked<'mark>(mark: &'mark str, key: &str) -> Option<&'mark str> {
    mark.strip_prefix("<!-- ")?
        .strip_suffix(" -->")?
        .strip_prefix(key)?
        .strip_prefix(": ")
}

/// A folder for the commands of one page.
struct Shell {
    place: Workplace,
    tools: Workplace,
}

impl Shell {
    fn new() -> Shell {
        let tools = Workplace::new(&[]);
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_confq"), tools.path("confq")).unwrap();
        Shell {
            place: Workplace::new(&[]),
            tools,
        }
    }

    /// The output and the messages of one line, in the order in which a person sees them.
    fn run(&self, line: &str) -> String {
        let path = format!(
            "{}:{}",
            self.tools.path("").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let output = Command::new("bash")
            .args(["--norc", "-c", &format!("exec 2>&1\n{line}")])
            .current_dir(self.place.path(""))
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.tools.path(""))
            .env("TMPDIR", self.tools.path(""))
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("EDITOR", "false")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "init.defaultBranch")
            .env("GIT_CONFIG_VALUE_0", "main")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }
}

/// Runs the commands of a page from top to bottom and gives back the page with the real output.
fn played(name: &str, page: &str) -> String {
    let shell = Shell::new();
    let mut result = String::new();
    for piece in pieces(page) {
        match piece.language.as_deref() {
            None => {
                for hidden in piece.text.split("<!-- run\n").skip(1) {
                    let lines = hidden.split("\n-->").next().unwrap();
                    let output = shell.run(&format!("set -e\n{lines}"));
                    assert_eq!(output, "", "{name}: the hidden commands say something");
                }
            }
            Some("console") => {
                assert!(
                    piece.text.starts_with("$ "),
                    "{name}: a block with commands starts with $"
                );
                for step in format!("\n{}", piece.text).split("\n$ ").skip(1) {
                    let line = step.lines().next().unwrap();
                    result.push_str(&format!("$ {line}\n{}", shell.run(line)));
                }
                continue;
            }
            Some(_) => {
                if let Some(file) = marked(&piece.mark, "file") {
                    shell.place.write(file, &piece.text);
                }
            }
        }
        result.push_str(&piece.text);
    }
    result
}

/// Names of files and calls get the version of today.
fn with_version(mut page: String) -> String {
    for start in [
        "confq@v",
        "confq@",
        "confq-cli==",
        "confq-",
        "confq_",
        "confq:",
        "mekkyz/confq\n    rev: v",
        "CONFQ_VERSION=",
    ] {
        let mut pieces = page.split(start);
        let mut renewed = pieces.next().unwrap().to_owned();
        for piece in pieces {
            let is_number = |letter: char| letter.is_ascii_digit() || letter == '.';
            let rest = piece.trim_start_matches(is_number);
            let (version, rest) = if piece.strip_suffix(rest).unwrap().matches('.').count() == 2 {
                (env!("CARGO_PKG_VERSION"), rest)
            } else {
                ("", piece)
            };
            renewed.extend([start, version, rest]);
        }
        page = renewed;
    }
    page
}

/// Some versions of git show 8 letters of a commit, others 7.
fn with_short_ids(text: &str) -> String {
    let short = |word: &str| -> String {
        let is_id = (7..=40).contains(&word.len()) && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        word.chars().take(if is_id { 7 } else { usize::MAX }).collect()
    };
    let line = |line: &str| line.split(' ').map(short).collect::<Vec<_>>().join(" ");
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// `cargo install` without `--locked` would take a newer library, and its functions can be others.
#[test]
fn the_program_takes_only_the_library_of_its_version() {
    let settings = fs::read_to_string(project().join("Cargo.toml")).unwrap();
    let library = settings.lines().find(|line| line.starts_with("confq-core = ")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(library.contains(&format!("version = \"={version}\"")), "{library}");
}

#[test]
fn every_command_gives_the_output_of_the_page() {
    let mut count = 0;
    let mut wrong = Vec::new();
    for (name, page) in pages() {
        let played = with_version(played(&name, &page));
        count += page.matches("\n$ ").count();
        if with_short_ids(&played) == with_short_ids(&page) {
            continue;
        }
        if is_renewing() {
            fs::write(project().join(&name), played).unwrap();
            continue;
        }
        let first = page
            .lines()
            .zip(played.lines())
            .position(|(shown, real)| with_short_ids(shown) != with_short_ids(real))
            .unwrap_or(0);
        let shown: Vec<&str> = page.lines().skip(first).take(6).collect();
        let real: Vec<&str> = played.lines().skip(first).take(6).collect();
        wrong.push(format!(
            "{name}:{} shows\n{}\nbut it should be\n{}\n",
            first + 1,
            shown.join("\n"),
            real.join("\n")
        ));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(count > 80, "only {count} commands were found");
}

#[test]
fn every_other_command_says_why_it_is_not_run() {
    // the test below runs the commands of the skill, and a comment there would be read by every agent
    for (name, page) in pages().into_iter().filter(|(name, _)| name != SKILL) {
        for piece in pieces(&page) {
            let is_command = matches!(piece.language.as_deref(), Some("sh" | "bash" | "powershell" | "shell"));
            let reason = marked(&piece.mark, "not run");
            let is_run_below = marked(&piece.mark, "file").is_some_and(|file| page.contains(&format!("\n$ sh {file}")));
            assert!(
                !is_command || is_run_below || reason.is_some_and(|reason| reason.len() > 5),
                "{name}: no reason above\n{}",
                piece.text
            );
            assert_ne!(
                piece.language.as_deref(),
                Some(""),
                "{name}: a block without a language\n{}",
                piece.text
            );
        }
    }
}

#[test]
fn every_command_of_the_skill_works() {
    let page = fs::read_to_string(project().join(SKILL)).unwrap();
    let (head, body) = page.strip_prefix("---\n").unwrap().split_once("\n---\n").unwrap();
    let files = [
        ("head.yml", head),
        (
            "compose.yml",
            "services:\n  web:\n    image: nginx:1.27\n    ports: [\"80:80\"]\n    environment: [PORT=80]\n    \
             depends_on: [db]\n  db: {image: postgres:17}\n  \
             cache: {image: redis:8}\n",
        ),
        (".env", "DB_PASSWORD=old\n"),
        ("password.txt", "new\n"),
        ("ci.yml", "jobs:\n  test:\n    steps:\n      - run: npm test\n"),
        ("test.sh", "npm ci\nnpm test\n"),
        ("old.yml", "a: 1\nb: 2\n"),
        ("new.yml", "b: 2\na: 1\n"),
        (
            "k8s/shop.yml",
            "kind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1\n  containers:\n    - name: web\n      \
             image: ghcr.io/shop/web:1.9\n---\nkind: Service\nmetadata: {name: web}\n---\nkind: Deployment\nmetadata: {name: worker}\nspec: {replicas: 1}\n",
        ),
    ];
    let shell = Shell::new();
    files.iter().for_each(|(name, text)| shell.place.write(name, text));
    shell.run("git init -q . && git add . && git -c user.name=a -c user.email=a@example.com commit -qm start");
    assert_eq!(shell.run("confq get head.yml name"), "confq\n");
    // the open form allows 1024 characters
    let description = shell.run("confq get head.yml description").trim_end().chars().count();
    assert!((100..=1024).contains(&description), "{description} characters");
    let blocks = pieces(body)
        .into_iter()
        .filter(|piece| piece.language.as_deref() == Some("sh"));
    let lines: Vec<String> = blocks.flat_map(|piece| typed_commands(&piece.text)).collect();
    assert!(lines.len() > 10, "{lines:?}");
    for line in lines {
        shell.run("git checkout -q .");
        let said = shell.run(&format!("{line}\necho \"exit $?\""));
        assert!(said.ends_with("exit 0\n"), "{line}\n{said}");
        let only_shows = ["paths", "get", "log", "lint", "validate", "diff"]
            .iter()
            .any(|name| line.starts_with(&format!("confq {name} ")));
        let is_changed = !shell.run("git status --short").is_empty();
        assert_eq!(is_changed, !only_shows, "{line}\n{said}");
    }
}

#[test]
fn the_rules_for_agents_allow_no_command_that_writes() {
    let page = fs::read_to_string(project().join("docs/scripts-and-agents.md")).unwrap();
    let place = Workplace::new(&[]);
    let mut starts = Vec::new();
    for rule in page.lines().filter(|line| !line.contains("\"ask\"")) {
        let Some((_, start)) = rule.split_once("\"Bash(confq ") else {
            continue;
        };
        starts.push(start.split_once(" *)").unwrap().0);
    }
    assert!(starts.len() > 10, "{starts:?}");
    for start in starts {
        let (command, first) = start.split_once(' ').unwrap_or((start, ""));
        let help = place.run(&[command, "--help"]).output;
        assert!(help.contains(&format!("confq {command} ")), "{help}");
        // a command that can write has this flag
        let can_write = help.contains("-n, --dry-run");
        let still_asks = page.contains(&format!("\"Bash(confq {command} *--repair*)\""));
        assert_eq!(can_write && !still_asks, first == "--dry-run", "{start}");
        let is_for_codex = page.lines().any(|line| {
            line.starts_with("prefix_rule(")
                && line.contains(&format!("\"{command}\""))
                && line.contains("--dry-run") == can_write
        });
        assert!(is_for_codex, "{command}");
    }
}

/// The lines of a block without those that are only a comment.
fn typed_commands(block: &str) -> Vec<String> {
    let is_command = |line: &&str| !line.trim().is_empty() && !line.starts_with('#');
    block.lines().filter(is_command).map(String::from).collect()
}

/// Everything between two backticks on a line.
fn code_spans(text: &str) -> Vec<String> {
    let in_line = |line: &str| -> Vec<String> { line.split('`').skip(1).step_by(2).map(String::from).collect() };
    text.lines().flat_map(in_line).collect()
}

#[test]
fn mentioned_commands_and_flags_exist() {
    let place = Workplace::new(&[]);
    let front = place.run(&["--help"]).output;
    let commands: BTreeSet<&str> = front
        .lines()
        .filter_map(|line| line.strip_prefix("  ")?.split_once("  "))
        .map(|(name, _)| name)
        .filter(|name| name.chars().all(char::is_alphabetic))
        .collect();
    assert!(commands.len() > 15, "{commands:?}");
    let mut count = 0;
    for (name, page) in pages() {
        for piece in pieces(&page) {
            let mentioned = if piece.language.is_none() {
                code_spans(&piece.text)
            } else if piece.language.as_deref() == Some("yaml") || marked(&piece.mark, "not run").is_some() {
                // workflows and hooks have commands too
                piece.text.lines().map(String::from).collect()
            } else {
                continue;
            };
            for code in mentioned {
                let code = format!(" {code}");
                let Some((_, call)) = code.split_once(" confq ") else {
                    continue;
                };
                let call = call.split(" | ").next().unwrap();
                let first = call.split(' ').next().unwrap();
                let is_file = first.contains('.') || first.chars().any(char::is_uppercase) || first.starts_with('-');
                assert!(
                    commands.contains(first) || is_file,
                    "{name}: there is no command {first} in `{code}`"
                );
                let help = if is_file {
                    front.clone()
                } else {
                    place.run(&[first, "--help"]).output
                };
                let flags_of = |text: &str| -> BTreeSet<String> {
                    let words = text.split(|letter: char| !letter.is_alphanumeric() && letter != '-');
                    // -- alone only ends the flags
                    let is_flag = |word: &&str| word.starts_with("--") && word.len() > 2;
                    words.filter(is_flag).map(String::from).collect()
                };
                let known = flags_of(&help);
                for flag in flags_of(call) {
                    assert!(known.contains(&flag), "{name}: there is no {flag} in `{code}`");
                }
                count += 1;
            }
        }
    }
    assert!(count > 25, "only {count} mentioned commands were found");
}

/// The name that GitHub gives to a heading.
fn anchor(heading: &str) -> String {
    heading
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .filter(|letter| letter.is_alphanumeric() || matches!(letter, ' ' | '-' | '_'))
        .map(|letter| if letter == ' ' { '-' } else { letter })
        .collect()
}

/// The file of the project behind an address of the site or of GitHub.
fn file_at(address: &str) -> Option<String> {
    let Some(page) = address.strip_prefix("https://confq.dev/docs/") else {
        let file = address.strip_prefix("https://github.com/mekkyz/confq/blob/main/");
        return file
            .or_else(|| address.strip_prefix("https://raw.githubusercontent.com/mekkyz/confq/main/"))
            .map(String::from);
    };
    let page = page.trim_end_matches('/');
    Some(match page.strip_prefix("commands/") {
        Some(command) => format!("docs/commands/confq-{command}.md"),
        None if page.is_empty() => "docs/README.md".into(),
        None if page == "changelog" => "CHANGELOG.md".into(),
        None if page == "commands" => "docs/commands/confq.md".into(),
        None => format!("docs/{page}.md"),
    })
}

#[test]
fn every_link_leads_to_a_place_that_is_there() {
    let anchors = |page: &str| -> BTreeSet<String> {
        let texts = pieces(page).into_iter().filter(|piece| piece.language.is_none());
        let lines: Vec<String> = texts
            .flat_map(|piece| piece.text.lines().map(String::from).collect::<Vec<_>>())
            .collect();
        lines
            .iter()
            .filter(|line| line.starts_with('#'))
            .map(|line| anchor(line))
            .collect()
    };
    let mut count = 0;
    for (name, page) in pages() {
        let text: String = pieces(&page)
            .into_iter()
            .filter(|piece| piece.language.is_none())
            .map(|piece| piece.text)
            .collect();
        let folder = project().join(&name).parent().unwrap().to_owned();
        for link in text.split("](").skip(1) {
            let link = link.split(')').next().unwrap();
            let (file, place) = link.split_once('#').unwrap_or((link, ""));
            let target = if let Some(file) = file_at(file) {
                project().join(file)
            } else if link.starts_with("https://") {
                continue;
            } else if file.is_empty() {
                project().join(&name)
            } else {
                assert_ne!(
                    name, "README.md",
                    "crates.io, npm and PyPI need the whole address of {link}"
                );
                folder.join(file)
            };
            assert!(target.exists(), "{name}: there is no {link}");
            if !place.is_empty() {
                let content = fs::read_to_string(target).unwrap();
                assert!(anchors(&content).contains(place), "{name}: there is no {link}");
            }
            count += 1;
        }
    }
    assert!(count > 20, "only {count} links were found");
}

/// Neovim takes the file from the repository, and older versions need what the page shows.
#[test]
fn the_page_has_the_settings_that_neovim_takes_from_here() {
    let file = fs::read_to_string(project().join("lsp/confq.lua")).unwrap();
    let (comment, settings) = file.split_once('\n').unwrap();
    assert!(comment.starts_with("-- "), "{comment}");
    let page = &pages()["docs/editors.md"];
    let install = format!("vim.pack.add({{ '{}' }})", env!("CARGO_PKG_REPOSITORY"));
    for block in [format!("{install}\nvim.lsp.enable('confq')\n"), settings.into()] {
        assert!(page.contains(&format!("```lua\n{block}```\n")), "{block}");
    }
}

/// A page of a command in three pieces. The one in the middle is written by hand.
fn around_the_examples(page: &str) -> (&str, &str, &str) {
    let (rest, flags) = page.split_at(page.find("\n## Flags\n").unwrap_or(page.len()));
    let (start, examples) = rest.split_at(rest.find("## Examples\n").unwrap_or(rest.len()));
    (start, examples, flags)
}

/// The lines of the blocks, each without its explanation.
fn typed_lines(examples: &str) -> BTreeSet<String> {
    let blocks = pieces(examples).into_iter().filter(|piece| piece.language.is_some());
    let lines: Vec<String> = blocks
        .flat_map(|piece| piece.text.lines().map(String::from).collect::<Vec<_>>())
        .collect();
    let typed = |line: &String| line.trim_start_matches("$ ").split("   ").next().unwrap().to_owned();
    lines.iter().map(typed).collect()
}

#[test]
fn the_pages_of_the_commands_are_the_help() {
    let folder = project().join("docs/commands");
    let place = Workplace::new(&[("pages/confq-get.md", "an old page")]);
    place.run(&["docs", "pages"]).expect(0, "", &[]);
    let written: BTreeMap<String, String> = place
        .all()
        .into_iter()
        .filter_map(|(name, text)| Some((name.strip_prefix("pages/")?.to_owned(), text)))
        .filter(|(name, _)| !name.is_empty())
        .collect();
    if is_renewing() {
        for (name, text) in &written {
            let kept = fs::read_to_string(folder.join(name)).unwrap_or_default();
            let ((start, examples, end), (_, by_hand, _)) = (around_the_examples(text), around_the_examples(&kept));
            let examples = if by_hand.is_empty() { examples } else { by_hand };
            fs::write(folder.join(name), format!("{start}{examples}{end}")).unwrap();
        }
    }
    let mut kept = BTreeMap::new();
    for entry in fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if is_renewing() && !written.contains_key(&name) {
            fs::remove_file(path).unwrap();
            continue;
        }
        kept.insert(name, fs::read_to_string(path).unwrap());
    }
    for (name, text) in &written {
        let kept = kept.get(name).unwrap_or_else(|| panic!("there is no {name}"));
        let ((start, examples, end), (kept_start, by_hand, kept_end)) =
            (around_the_examples(text), around_the_examples(kept));
        assert_eq!((kept_start, kept_end), (start, end), "{name} is not the help of today");
        let shown = typed_lines(by_hand);
        for example in typed_lines(examples) {
            assert!(shown.contains(&example), "{name} does not show the example {example}");
        }
    }
    assert_eq!(
        kept.keys().collect::<Vec<_>>(),
        written.keys().collect::<Vec<_>>(),
        "the names of the pages"
    );
}

#[test]
fn the_page_about_lint_has_every_rule() {
    let place = Workplace::new(&[("a.yml", "a: no\n")]);
    let report = place.run(&["lint", "--format", "sarif", "a.yml"]).output;
    let rules: Vec<&str> = report
        .split("{\"id\": \"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert!(rules.len() > 8, "{rules:?}");
    let page = fs::read_to_string(project().join("docs/lint.md")).unwrap();
    for rule in rules {
        assert!(
            page.contains(&format!("\n## {rule}\n")),
            "docs/lint.md has no part about {rule}"
        );
    }
}

/// The numbers belong to one version, and this one can still have the old name.
#[test]
fn the_comparison_names_the_version_that_was_measured() {
    let read = |name: &str| fs::read_to_string(project().join(name)).unwrap();
    let tools = read("comparison/tools.json");
    let tool = tools.split("\"confq\": {").nth(1).unwrap().split('}').next().unwrap();
    let version = tool.split("\"version\": \"").nth(1).unwrap().split('"').next().unwrap();
    let old = if tool.contains("\"program\": \"ymlio") {
        ", which was called ymlio then"
    } else {
        ""
    };
    let sentence = format!("Measured is version {version} of confq{old}.");
    assert!(read("docs/comparison.md").contains(&sentence), "{sentence}");
}

/// PyPI does not allow the name confq, so that package can only be one of a stranger.
#[test]
fn every_page_has_the_name_for_pypi() {
    let mut open = vec![project()];
    let mut count = 0;
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if !["target", "node_modules", "dist", ".git", "out"].contains(&name.as_str()) {
                    open.push(path);
                }
                continue;
            }
            let is_page = [".md", ".yml", ".yaml", ".toml", ".astro", ".sh"]
                .iter()
                .any(|end| name.ends_with(end));
            let Some(text) = fs::read_to_string(&path).ok().filter(|_| is_page) else {
                continue;
            };
            count += 1;
            for start in [
                "pip install ",
                "pipx install ",
                "uv tool install ",
                "uvx ",
                "pypi.org/project/",
            ] {
                for rest in text.split(start).skip(1).filter(|rest| rest.starts_with("confq")) {
                    assert!(rest.starts_with("confq-cli"), "{}: {start}confq", path.display());
                }
            }
            assert!(!text.contains("confq=="), "{}: confq==", path.display());
        }
    }
    assert!(count > 60, "{count}");
}
