//! Writes changes as commands, so that the same can be done in a script.

use super::engine::{Action, Change};
use super::pen::width;
use ymlio_core::ReadAs;

/// Longer commands get one line for each value.
const LONGEST: usize = 74;

/// Puts a word into quotes if the shell would read it in another way.
pub(super) fn quoted(word: &str) -> String {
    let is_plain = |letter: char| letter.is_alphanumeric() || "._-/:@=,+%".contains(letter);
    if !word.is_empty() && word.chars().all(is_plain) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// One call of the program, with everything behind the file.
struct Call {
    command: String,
    arguments: Vec<String>,
}

pub(super) fn for_changes(file: &str, changes: &[Change], has_documents: bool) -> Vec<String> {
    let mut calls: Vec<Call> = Vec::new();
    for change in changes {
        let path = quoted(&change.path.to_string());
        let (name, argument) = match &change.action {
            Action::Set { value, read_as } => {
                let name = match read_as {
                    ReadAs::LikeBefore => "set",
                    ReadAs::Text => "set --text",
                    ReadAs::Yaml => "set --yaml",
                };
                (name, format!("{path} {}", quoted(value)))
            }
            Action::Delete => ("delete", path),
            Action::Edit { .. } => ("edit", path),
        };
        let document = if has_documents {
            format!(" --document {}", change.document + 1)
        } else {
            String::new()
        };
        let command = format!("ymlio {name}{document} {}", quoted(file));
        match calls.last_mut() {
            // one call changes several values, but edits only one part
            Some(last) if last.command == command && name != "edit" => last.arguments.push(argument),
            _ => calls.push(Call {
                command,
                arguments: vec![argument],
            }),
        }
    }
    calls.into_iter().map(show).collect()
}

fn show(call: Call) -> String {
    let short = format!("{} {}", call.command, call.arguments.join(" "));
    if width(&short) <= LONGEST {
        return short;
    }
    format!("{} \\\n  {}", call.command, call.arguments.join(" \\\n  "))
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
            },
        }
    }

    #[test]
    fn words_are_safe_for_a_shell() {
        for (word, expected) in [
            ("nginx:1.29", "nginx:1.29"),
            ("", "''"),
            ("a b", "'a b'"),
            ("it's", "'it'\\''s'"),
            ("a[0]", "'a[0]'"),
            ("$HOME", "'$HOME'"),
            ("größe", "größe"),
        ] {
            assert_eq!(quoted(word), expected);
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
            set("list[+]", "x y", ReadAs::LikeBefore),
            set("c", "no", ReadAs::Text),
            delete,
        ];
        assert_eq!(
            for_changes("my file.yml", &changes, false),
            [
                "ymlio set 'my file.yml' a 1 'list[+]' 'x y'",
                "ymlio set --text 'my file.yml' c no",
                "ymlio delete 'my file.yml' b"
            ]
        );
        assert_eq!(
            for_changes("f.yml", changes.get(..1).unwrap(), true),
            ["ymlio set --document 1 f.yml a 1"]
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
            for_changes("f.yml", &changes, false),
            [format!("ymlio set f.yml \\\n  services.web.image {value} \\\n  b 2")]
        );
    }
}
