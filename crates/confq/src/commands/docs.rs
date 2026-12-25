//! `confq docs`: one page for each command, made from its help.

use super::{ALL, Entry, Group};
use crate::command_line::Call;
use crate::command_line::help::front_page;
use crate::failure::{Answer, Result};
use crate::files::{Options, Planned};
use crate::output::{Ink, plural, say};
use crate::writing::write_all;
use clap::{Arg, Command, ValueHint};
use std::collections::BTreeSet;
use std::path::Path;

pub(super) const ENTRY: Entry = Entry {
    name: "docs",
    group: None,
    line: "",
    summary: "Write one Markdown page for each command",
    text: "The pages are made from the help. Existing pages are overwritten.",
    usage: "DIR",
    examples: "  confq docs docs/commands",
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
    let mut pages = vec![Planned::file("confq.md", overview())];
    pages.extend(shown().map(|entry| Planned::file(format!("confq-{}.md", entry.name), page(entry))));
    let count = pages.len();
    let options = Options {
        force: true,
        ..Options::default()
    };
    write_all(Path::new(&folder), pages, &options)?;
    say(format!("{} in {folder}", plural(count, "page")));
    Ok(Answer::Fine)
}

const VIEW: &str = "\
```text
confq FILE [--plain] [--theme dark|light|terminal] [--no-mouse]
confq COMMAND
```

`confq FILE` opens the [interactive view](../view.md), to look around in a file and change it. `--plain` does the same in questions and
answers, line by line. `--theme` chooses the colours, and `--no-mouse` leaves the mouse to the terminal. In a pipe, `confq FILE` prints
every path with its value.

In TOML files, [some commands do not work yet](../toml.md#what-does-not-work-yet).

`confq COMMAND --help` prints the page of a command in the terminal. [How to write a path](../path-syntax.md) and what the
[exit codes](../programs.md#exit-codes) mean is the same for all commands.
";

fn overview() -> String {
    let front = front_page(Ink::off());
    let sentences: Vec<&str> = front.lines().take_while(|line| !line.is_empty()).collect();
    let mut page = format!("# confq\n\n{}\n\n{VIEW}\n## Commands\n", sentences.join(" "));
    for group in Group::ALL {
        page.push_str(&format!("\n### {}\n\n", group.title()));
        for entry in ALL.iter().filter(|entry| entry.group == Some(group)) {
            page.push_str(&format!("- [{0}](confq-{0}.md): {1}\n", entry.name, entry.line));
        }
    }
    page
}

fn page(entry: &Entry) -> String {
    let usage = entry.usage_lines().join("\n");
    let examples = entry.examples.trim_matches('\n').lines();
    let examples: String = examples
        .map(|line| format!("{}\n", line.strip_prefix("  ").unwrap_or(line).trim_end()))
        .collect();
    let flags = flags(entry);
    let flags = if flags.is_empty() {
        flags
    } else {
        format!("\n## Flags\n{flags}")
    };
    format!(
        "# confq {}\n\n{}.\n\n```text\n{usage}\n```\n\n{}\n\n## Examples\n\n```sh\n{examples}```\n{flags}",
        entry.name,
        entry.summary,
        description(entry),
    )
}

/// Paragraphs that are indented are kept line by line.
fn description(entry: &Entry) -> String {
    let words = placeholders(entry);
    let paragraph = |text: &str| {
        if text.lines().all(|line| line.starts_with("  ")) {
            let lines: Vec<&str> = text.lines().map(|line| line.get(2..).unwrap_or_default()).collect();
            format!("```text\n{}\n```", lines.join("\n"))
        } else {
            with_code(&text.replace('\n', " "), &words)
        }
    };
    let text = entry.text.trim_matches('\n');
    text.split("\n\n").map(paragraph).collect::<Vec<_>>().join("\n\n")
}

fn flags(entry: &Entry) -> String {
    let words = placeholders(entry);
    let command = (entry.define)(Command::new(entry.name));
    let mut text = String::new();
    for argument in command.get_arguments().filter(|argument| !argument.is_hide_set()) {
        let Some(long) = argument.get_long() else { continue };
        text.push_str(&format!("\n### `--{long}`\n\n"));
        let value = argument.get_value_names().and_then(<[_]>::first);
        if argument.get_short().is_some() || value.is_some() {
            let short = argument.get_short().map(|short| format!("`-{short}`, "));
            let value = value.map(|value| format!(" <{value}>"));
            let (short, value) = (short.unwrap_or_default(), value.unwrap_or_default());
            text.push_str(&format!("{short}`--{long}{value}`\n\n"));
        }
        let help = argument.get_help().map(ToString::to_string).unwrap_or_default();
        text.push_str(&format!("{}.\n", with_code(&help.replace('\n', " "), &words)));
    }
    text
}

/// The words in capital letters that stand for something, such as `FILE`.
fn placeholders(entry: &Entry) -> BTreeSet<String> {
    let command = (entry.define)(Command::new(entry.name));
    let names = command
        .get_arguments()
        .filter_map(|argument| argument.get_value_names())
        .flatten();
    let names = names.map(ToString::to_string).chain([entry.usage.to_string()]);
    let words = |text: String| -> Vec<String> {
        let words = text.split(|letter: char| !letter.is_ascii_uppercase() && letter != '-');
        let words = words.map(|word| word.trim_matches('-'));
        words.filter(|word| !word.is_empty()).map(String::from).collect()
    };
    names.flat_map(words).collect()
}

/// Puts everything between single quotes into backticks, and words that are no usual words.
fn with_code(text: &str, placeholders: &BTreeSet<String>) -> String {
    let mut result = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let content = rest.trim_start_matches([' ', '(']);
        let (space, content) = rest.split_at(rest.len() - content.len());
        result.push_str(space);
        let quoted = content.strip_prefix('\'').and_then(|inside| inside.split_once('\''));
        let (word, after) = match quoted {
            Some(("", after)) => ("''", after),
            Some(quoted) => quoted,
            None => {
                let end = end_of_word(content);
                let word = content
                    .get(..end)
                    .unwrap_or_default()
                    .trim_end_matches(['.', ',', ':', ')']);
                (word, content.get(word.len()..).unwrap_or_default())
            }
        };
        if quoted.is_some() || is_code(word, placeholders) {
            result.push_str(&format!("`{word}`"));
        } else {
            result.push_str(word);
        }
        let marks = after.len() - after.trim_start_matches(['.', ',', ':', ')']).len();
        let (marks, after) = after.split_at_checked(marks).unwrap_or(("", after));
        result.push_str(marks);
        rest = after;
    }
    result
}

/// A space between double quotes does not end the word.
fn end_of_word(text: &str) -> usize {
    let mut is_quoted = false;
    let end = text.char_indices().find(|(_, letter)| {
        is_quoted ^= *letter == '"';
        *letter == ' ' && !is_quoted
    });
    end.map_or(text.len(), |(at, _)| at)
}

fn is_code(word: &str, placeholders: &BTreeSet<String>) -> bool {
    let has_dot_inside = word
        .trim_matches('"')
        .rsplit_once('.')
        .is_some_and(|(_, end)| !end.is_empty());
    word.starts_with('-')
        || word.contains(['<', '>', '[', ']', '{', '}', '*', '_', '|', '$', '=', '/', '\\'])
        || has_dot_inside
        || !word.is_empty() && word.split(':').all(|part| placeholders.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text without the blocks and without everything between two backticks.
    fn outside_of_code(page: &str) -> String {
        let blocks = page.split("```").step_by(2);
        blocks.flat_map(|text| text.split('`').step_by(2)).collect()
    }

    #[test]
    fn a_page_has_no_marks_of_markdown_outside_of_code() {
        for entry in ALL {
            let text = outside_of_code(&page(entry));
            assert!(!text.contains(['<', '*', '_', '[', '\'']), "{}: {text}", entry.name);
        }
    }

    #[test]
    fn code_is_found_in_a_sentence() {
        let words = BTreeSet::from(["FILE", "LINE"].map(String::from));
        for (text, expected) in [
            ("With - or 'a b', FILE stays.", "With `-` or `a b`, `FILE` stays."),
            ("Several (---), or --at: all", "Several (`---`), or `--at`: all"),
            ("FILE:LINE of a YAML file (Helm)", "`FILE:LINE` of a YAML file (Helm)"),
            ("such as EDITOR=\"code --wait\".", "such as `EDITOR=\"code --wait\"`."),
            (
                "With '' as a name.yml, it is \"no\".",
                "With `''` as a `name.yml`, it is \"no\".",
            ),
            ("it becomes {} or [].", "it becomes `{}` or `[]`."),
        ] {
            assert_eq!(with_code(text, &words), expected);
        }
    }

    #[test]
    fn each_flag_has_a_heading_of_its_own() {
        let split = super::super::find("split").map(flags).unwrap_or_default();
        let output = "\n### `--output`\n\n`-o`, `--output <DIR>`\n\nThe folder for the new files, default: this one.\n";
        assert!(split.starts_with(output), "{split}");
        assert!(
            split.contains("\n### `--stdout`\n\nPrint the parts, write nothing.\n"),
            "{split}"
        );
        assert!(!split.contains("--help"), "{split}");
    }
}
