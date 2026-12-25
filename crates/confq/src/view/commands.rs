//! Writes changes as commands, so that the same can be done in a script.

use super::engine::{Action, Change};
use super::pen::width;
use crate::command_line::shell_word;
use confq_core::ReadAs;
use confq_core::program::PROGRAM;

const LONGEST: usize = 74;

struct Call {
    command: String,
    arguments: Vec<String>,
    /// A value looks like a flag, so the flags have to end before it.
    has_dash: bool,
}

/// Without a file the text came from standard input.
pub(super) fn for_changes(
    file: Option<&str>,
    changes: &[Change],
    has_documents: bool,
    joins_deletes: bool,
) -> Vec<String> {
    let mut calls: Vec<Call> = Vec::new();
    for change in changes {
        let path = shell_word(&change.path.to_string());
        let mut has_dash = path.starts_with('-');
        let (name, argument) = match &change.action {
            Action::Set {
                value,
                read_as,
                is_odd_key,
            } => {
                let create = if *is_odd_key { " --create" } else { "" };
                let kind = match read_as {
                    ReadAs::LikeBefore => "",
                    ReadAs::Text => " --text",
                    ReadAs::Yaml => " --yaml",
                };
                has_dash |= value.starts_with('-');
                let argument = format!(" {path} {}", shell_word(value));
                (format!("set{create}{kind}"), argument)
            }
            Action::Delete => ("delete".into(), format!(" {path}")),
            Action::DeleteDocument => ("delete --whole".into(), String::new()),
            Action::Edit { .. } => ("edit".into(), format!(" {path}")),
        };
        let document = if has_documents {
            format!(" --document {}", change.document + 1)
        } else {
            String::new()
        };
        let command = format!("{PROGRAM} {name}{document}");
        // one call changes several values, but edits only one part
        let is_joined = match change.action {
            Action::Set { .. } => true,
            Action::Delete => joins_deletes,
            Action::DeleteDocument | Action::Edit { .. } => false,
        };
        match calls.last_mut() {
            Some(last) if last.command == command && is_joined => {
                last.arguments.push(argument);
                last.has_dash |= has_dash;
            }
            _ => calls.push(Call {
                command,
                arguments: vec![argument],
                has_dash,
            }),
        }
    }
    calls.into_iter().map(|call| show(&call, file)).collect()
}

fn show(call: &Call, file: Option<&str>) -> String {
    let end = if call.has_dash { " --" } else { "" };
    let start = format!("{}{end} {}", call.command, shell_word(file.unwrap_or("-")));
    let input = if file.is_none() { " < FILE" } else { "" };
    let short = format!("{start}{}{input}", call.arguments.concat());
    if width(&short) <= LONGEST {
        return short;
    }
    format!("{start} \\\n {}{input}", call.arguments.join(" \\\n "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(path: &str, value: &str, read_as: ReadAs) -> Change {
        Change {
            document: 0,
            path: path.parse().unwrap(),
            action: Action::Set {
                value: value.into(),
                read_as,
                is_odd_key: false,
            },
        }
    }

    #[test]
    fn changes_of_one_kind_become_one_command() {
        let delete = Change {
            document: 0,
            path: "b".parse().unwrap(),
            action: Action::Delete,
        };
        let changes = [
            set("a", "1", ReadAs::LikeBefore),
            set("list[+]", "it's", ReadAs::LikeBefore),
            set("c", "no", ReadAs::Text),
            delete,
        ];
        assert_eq!(
            for_changes(Some("my file.yml"), &changes, false, true),
            [
                "confq set 'my file.yml' a 1 'list[+]' \"it's\"",
                "confq set --text 'my file.yml' c no",
                "confq delete 'my file.yml' b"
            ]
        );
        assert_eq!(
            for_changes(Some("f.yml"), changes.get(..1).unwrap(), true, true),
            ["confq set --document 1 f.yml a 1"]
        );
    }

    #[test]
    fn a_value_that_looks_like_a_flag_is_none() {
        let changes = [set("a", "-5", ReadAs::LikeBefore), set("b", "--x", ReadAs::LikeBefore)];
        assert_eq!(
            for_changes(Some("f.yml"), &changes, false, true),
            ["confq set -- f.yml a -5 b --x"]
        );
    }

    #[test]
    fn a_long_command_has_several_lines() {
        let value = "x".repeat(40);
        let changes = [
            set("services.web.image", &value, ReadAs::LikeBefore),
            set("b", "2", ReadAs::LikeBefore),
        ];
        assert_eq!(
            for_changes(Some("f.yml"), &changes, false, true),
            [format!("confq set f.yml \\\n  services.web.image {value} \\\n  b 2")]
        );
    }
}
