//! The help: the first page, and one page for each command.

use super::command;
use crate::commands::{ALL, Group};
use crate::failure::{Answer, Failure, Result};
use crate::output::{Colour, Ink, print_bytes, say_line};
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;

const TRY: &[&str] = &[
    "confq compose.yml",
    "confq paths compose.yml --depth 2",
    "confq get compose.yml services.web.image",
    "confq get k8s '[**].containers[*].image'",
    "confq set compose.yml services.web.image nginx:1.29",
    "confq set compose.yml 'services[*].restart' always --without 'services[*].restart'",
    "confq delete compose.yml services.db",
    "confq split compose.yml --at services -o services",
];

pub(crate) fn front_page(ink: Ink) -> String {
    let mut page = String::from("Changes YAML, JSON and TOML files without touching anything else in them.\n\n");
    let ways = [
        (
            "confq FILE",
            "look around in a file and change it, with keys or the mouse",
        ),
        ("confq FILE --plain", "the same in questions and answers, line by line"),
        ("confq FILE | grep x", "every path with its value, one on each line"),
    ];
    for (way, text) in ways {
        let space = " ".repeat(22_usize.saturating_sub(way.len()));
        page.push_str(&format!("  {}{space}{text}\n", ink.paint(Colour::Heading, way)));
    }
    for group in Group::ALL {
        page.push_str(&format!("\n{}\n", ink.paint(Colour::Grey, group.title())));
        let entries = ALL.iter().filter(|entry| entry.group == Some(group));
        let mut lines: Vec<(&str, &str)> = entries.map(|entry| (entry.name, entry.line)).collect();
        if group == Group::More {
            lines.push(("help", "this page, or the help of a command"));
        }
        for (name, line) in lines {
            let space = " ".repeat(12_usize.saturating_sub(name.len()));
            page.push_str(&format!("  {}{space}{line}\n", ink.paint(Colour::Heading, name)));
        }
    }
    page.push_str(&format!("\n{}\n", ink.paint(Colour::Grey, "Try")));
    for line in TRY {
        page.push_str(&format!("  {line}\n"));
    }
    page.push_str(&format!(
        "\n{}\n  FILE can be a folder. Then all .yml and .yaml files in it are changed, or none.\n  \
         --document 2 or --document Deployment/web is one of several documents (---), and\n  \
         --where kind=Deployment is every one that fits. If --where or --without starts with\n  \
         the same [*] as the path, it chooses entries, such as services.\n  \
         set adds a key if only the last one of the path is missing, --create adds the others too.\n  \
         In a folder, every new key needs --create, with --where or a [*].\n  \
         'ports[+]' is a new item at the end, patch puts one in the middle.\n  \
         A text stays a text. For a new key, VALUE can be '{{a: 1, b: [2]}}', in TOML '{{ a = 1 }}'.\n  \
         set --tag gives images a new tag and keeps their names, such as 'shop/*:2.1'.\n  \
         delete takes the comments of an entry along. With --document and --whole, all of it goes.\n  \
         -n shows the changed lines and writes nothing.\n",
        ink.paint(Colour::Grey, "Good to know for set and delete")
    ));
    page.push_str(&format!(
        "\n{}\n  A path such as services.web.ports[0] leads to a value, and so does a line: compose.yml:14\n  \
         [*] is every entry and [**] any depth, in a file or a folder.\n  \
         Only get, paths, set, delete, lint, diff and log know TOML, HCL, .env and INI too.\n  \
         rename knows all of them but HCL, and sort and lsp know TOML.\n  \
         The file name - is standard input, and --language toml says what comes in.\n  \
         JSON files such as package.json and tsconfig.json work too, and keep their comments.\n  \
         {PROGRAM} FILE takes --theme dark|light|terminal and --no-mouse too.\n  \
         Exit codes: 0 fine, 1 a difference, a finding or a conflict, 2 wrong use or an error.\n  \
         {PROGRAM} COMMAND --help says more about a command. Data and messages never mix.\n",
        ink.paint(Colour::Grey, "Paths, input and exit codes")
    ));
    let mut page = PROGRAM.typed_in(&page);
    if PROGRAM.is_old() {
        page.push_str("\nSince version 1.4, ymlio is called confq. The command ymlio keeps working.\n");
    }
    page
}

pub(crate) fn show(names: &[String]) -> Result<Answer> {
    let ink = Ink::for_data();
    let Some(name) = names.first().filter(|name| !name.starts_with('-') && *name != "help") else {
        print_bytes(front_page(ink).as_bytes())?;
        return Ok(Answer::Fine);
    };
    let Some(page) = page(name, ink) else {
        let failure = Failure::new(format!("there is no command {name}"));
        let similar = closest(name, ALL.iter().map(|entry| entry.name));
        return Err(match similar {
            Some(similar) => failure.tip(format!("did you mean {PROGRAM} help {similar}")),
            None => failure.tip(format!("{PROGRAM} --help shows all commands")),
        });
    };
    print_bytes(page.as_bytes())?;
    Ok(Answer::Fine)
}

fn page(name: &str, ink: Ink) -> Option<String> {
    let mut root = command();
    root.build();
    let page = PROGRAM.typed_in(&root.find_subcommand_mut(name)?.render_help().to_string());
    let lines: Vec<String> = page
        .trim_end()
        .lines()
        .map(|line| painted(line.trim_end(), ink))
        .collect();
    Some(lines.join("\n") + "\n")
}

fn painted(line: &str, ink: Ink) -> String {
    if !ink.is_on() {
        return line.to_string();
    }
    if let Some((heading, rest)) = line.split_once(':').filter(|(word, _)| is_heading(word)) {
        return format!("{}{rest}", ink.paint(Colour::Grey, &format!("{heading}:")));
    }
    let content = line.trim_start();
    let is_name =
        content.starts_with("--") || content.starts_with('-') && content.contains(", --") || content.starts_with('[');
    let end = content.find("  ").unwrap_or(content.len());
    match content.split_at_checked(end) {
        Some((name, rest)) if is_name => {
            let space = line.get(..line.len() - content.len()).unwrap_or_default();
            format!("{space}{}{rest}", ink.paint(Colour::Cyan, name))
        }
        _ => line.to_string(),
    }
}

fn is_heading(word: &str) -> bool {
    matches!(word, "Usage" | "Arguments" | "Options" | "Examples")
}

/// The first page on standard error, for a script that calls `confq` without anything.
pub(crate) fn say_front_page() {
    say_line(front_page(Ink::for_messages()).trim_end_matches('\n'));
}
