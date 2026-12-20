//! The help: the first page, and one page for each command.

use super::command;
use crate::commands::{ALL, Entry, Group};
use crate::failure::{Answer, Failure, Result};
use crate::output::{Colour, Ink, print_bytes, say_line};
use ymlio_core::suggest::closest;

const TRY: &[&str] = &[
    "ymlio compose.yml",
    "ymlio get compose.yml services.web.image",
    "ymlio set compose.yml services.web.image nginx:1.29",
    "ymlio split compose.yml --at services -o services",
];

/// The first page. Commands stand in the order in which people need them.
pub(crate) fn front_page(ink: Ink) -> String {
    let mut page =
        String::from("Takes YAML files apart and puts them together again.\nWhat you do not touch stays as it is.\n\n");
    let ways = [
        (
            "ymlio FILE",
            "look around in a file and change it, with keys or the mouse",
        ),
        ("ymlio FILE --plain", "the same in questions and answers, line by line"),
        (
            "ymlio FILE | grep x",
            "every path with its value, if no person is there",
        ),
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
        "\n{}\n  A path such as services.web.ports[0] leads to a value, and so does a line: compose.yml:14\n  \
         The file name - is standard input. Data and messages never mix.\n  \
         ymlio FILE takes --theme dark|light|terminal and --no-mouse too.\n  \
         Exit codes: 0 fine, 1 a difference or a finding, 2 wrong use or an error.\n  \
         ymlio COMMAND --help says more about a command.\n",
        ink.paint(Colour::Grey, "Good to know")
    ));
    page
}

/// Prints the first page, or the page of a command.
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
            Some(similar) => failure.tip(format!("did you mean ymlio help {similar}")),
            None => failure.tip("ymlio --help shows all commands"),
        });
    };
    print_bytes(page.as_bytes())?;
    Ok(Answer::Fine)
}

/// The help of one command.
fn page(name: &str, ink: Ink) -> Option<String> {
    let mut root = command();
    root.build();
    let page = root.find_subcommand_mut(name)?.render_help().to_string();
    let lines: Vec<String> = page
        .trim_end()
        .lines()
        .map(|line| painted(line.trim_end(), ink))
        .collect();
    Some(lines.join("\n") + "\n")
}

/// Headings and the names of flags in colours.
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

/// The first page for a script that calls only `ymlio`.
pub(crate) fn say_front_page() {
    say_line(front_page(Ink::for_messages()).trim_end_matches('\n'));
}

/// The flags of a command as its help shows them.
pub(crate) fn flags(entry: &Entry) -> String {
    let page = page(entry.name, Ink::off()).unwrap_or_default();
    let options = page.split("\nOptions:\n").nth(1).unwrap_or_default();
    let options = options.split("\nExamples:\n").next().unwrap_or_default();
    options.trim_matches('\n').to_string()
}
