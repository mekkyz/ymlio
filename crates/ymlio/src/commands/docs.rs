//! `ymlio docs`: one page for each command. They are made from the help, so they never say something else.

use super::{ALL, Entry};
use crate::command_line::Call;
use crate::command_line::help::{flags, front_page};
use crate::failure::{Answer, Result};
use crate::files::{Options, Planned};
use crate::output::{Ink, plural, say};
use crate::writing::write_all;
use clap::{Arg, Command, ValueHint};
use std::path::Path;

pub(super) const ENTRY: Entry = Entry {
    name: "docs",
    group: None,
    line: "",
    summary: "Write one Markdown page for each command",
    text: "The pages are made from the help. Existing pages are overwritten.",
    usage: "DIR",
    examples: "  ymlio docs docs/commands",
    define,
    run,
};

fn define(command: Command) -> Command {
    command.arg(
        Arg::new("folder")
            .value_name("DIR")
            .value_hint(ValueHint::DirPath)
            .help("The folder for the pages"),
    )
}

fn run(call: &Call) -> Result<Answer> {
    let folder = call.needed("folder", "DIR")?;
    let shown = || ALL.iter().filter(|entry| entry.group.is_some());
    let mut pages = vec![Planned::file("ymlio.md", overview())];
    pages.extend(shown().map(|entry| Planned::file(format!("ymlio-{}.md", entry.name), page(entry))));
    let count = pages.len();
    let options = Options {
        force: true,
        ..Options::default()
    };
    write_all(Path::new(&folder), pages, &options)?;
    say(format!("{} in {folder}", plural(count, "page")));
    Ok(Answer::Fine)
}

fn overview() -> String {
    let commands = ALL.iter().filter(|entry| entry.group.is_some());
    let links: String = commands
        .map(|entry| format!("- [{0}](ymlio-{0}.md): {1}\n", entry.name, entry.line))
        .collect();
    let front = front_page(Ink::off());
    let examples = front
        .split("\nTry\n")
        .nth(1)
        .and_then(|rest| rest.split("\n\n").next())
        .unwrap_or_default();
    let examples: String = examples
        .lines()
        .map(|line| format!("{}\n", line.trim_start()))
        .collect();
    format!(
        "# ymlio\n\n## Description\n\n```text\n{}\n```\n\n## Examples\n\n```sh\n{examples}```\n\n## Commands\n\n{links}",
        front.trim_end()
    )
}

fn page(entry: &Entry) -> String {
    let usage: String = entry
        .usage
        .lines()
        .map(|line| format!("ymlio {} {line}\n", entry.name))
        .collect();
    let usage = if usage.is_empty() {
        format!("ymlio {}\n", entry.name)
    } else {
        usage
    };
    let examples = entry.examples.trim_matches('\n').lines();
    let examples: String = examples
        .map(|line| format!("{}\n", line.strip_prefix("  ").unwrap_or(line).trim_end()))
        .collect();
    format!(
        "# ymlio {}\n\n{}.\n\n```text\n{usage}```\n\n## Description\n\n```text\n{}\n```\n\n## Examples\n\n```sh\n{examples}```\n\n\
         ## Flags\n\n```text\n{}\n```\n",
        entry.name,
        entry.summary,
        entry.text.trim(),
        flags(entry)
    )
}
