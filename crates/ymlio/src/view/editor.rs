//! The editor of the person, with a file of its own that only this person can read.

use super::terminal::lend;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use ymlio_core::{Problem, Result};

/// Editors that open a file at a line with `+LINE`.
const KNOW_LINES: [&str; 9] = [
    "vi",
    "vim",
    "nvim",
    "nano",
    "emacs",
    "emacsclient",
    "micro",
    "kak",
    "joe",
];

fn problem(message: String) -> Problem {
    Problem::new("editor", message, "the variable EDITOR names your editor")
}

/// Lets somebody edit a text. The line is where the editor starts, the first one is 1.
pub(super) fn edit(text: &str, line: usize) -> Result<String> {
    let named = ["VISUAL", "EDITOR"].iter().filter_map(|name| std::env::var(name).ok());
    let editor = named.into_iter().find(|editor| !editor.trim().is_empty());
    let editor = editor.unwrap_or_else(|| if cfg!(windows) { "notepad" } else { "vi" }.into());
    let file = new_file(text).map_err(|error| problem(format!("there is no place for a file to edit: {error}")))?;
    lend(&file, || run(&editor, &file, line))
}

fn run(editor: &str, file: &Path, line: usize) -> Result<String> {
    let mut words = words_of(editor).into_iter();
    let program = words.next().unwrap_or_default();
    let name = Path::new(&program).file_stem().unwrap_or_default().to_string_lossy();
    let mut command = Command::new(&program);
    command.args(words);
    if line > 1 && KNOW_LINES.contains(&name.as_ref()) {
        command.arg(format!("+{line}"));
    }
    let status = command.arg(file).status();
    let status = status.map_err(|error| problem(format!("{program} does not start: {error}")))?;
    if !status.success() {
        return Err(problem(format!("{program} ended with an error, nothing changed")));
    }
    let bytes = std::fs::read(file).map_err(|error| problem(format!("the edited text cannot be read: {error}")))?;
    String::from_utf8(bytes).map_err(|_| problem("the edited text is not UTF-8".into()))
}

/// The words of a command such as `code --wait` or `"/my tools/vi" -f`.
fn words_of(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for letter in command.chars() {
        match letter {
            _ if quote == Some(letter) => quote = None,
            _ if quote.is_some() => word.get_or_insert_default().push(letter),
            '"' | '\'' => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            _ if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

fn new_file(text: &str) -> std::io::Result<PathBuf> {
    const MOST_ATTEMPTS: u32 = 100;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut number = 0;
    loop {
        let file = std::env::temp_dir().join(format!("ymlio-{}-{number}.yml", std::process::id()));
        match options.open(&file) {
            Ok(mut open) => {
                return match open.write_all(text.as_bytes()) {
                    Ok(()) => Ok(file),
                    Err(error) => {
                        let _ = std::fs::remove_file(&file);
                        Err(error)
                    }
                };
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists && number < MOST_ATTEMPTS => number += 1,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_into_words() {
        for (command, expected) in [
            ("vi", vec!["vi"]),
            (" code  --wait ", vec!["code", "--wait"]),
            ("\"/my tools/vi\" -c 'set ai'", vec!["/my tools/vi", "-c", "set ai"]),
            ("a\"b c\"d ''", vec!["ab cd", ""]),
        ] {
            assert_eq!(words_of(command), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_and_gone_afterwards() {
        let file = new_file("a: 1\n").unwrap();
        let rights = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions());
        assert_eq!(rights & 0o777, 0o600);
        let edited = lend(&file, || run("sh -c 'echo b: 2 >> \"$1\"' sh", &file, 1));
        assert_eq!(edited.unwrap(), "a: 1\nb: 2\n");
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_editor_that_fails_changes_nothing() {
        let file = new_file("a: 1\n").unwrap();
        assert!(
            run("false", &file, 1)
                .unwrap_err()
                .message
                .contains("ended with an error")
        );
        assert!(
            run("no-such-editor", &file, 1)
                .unwrap_err()
                .message
                .contains("does not start")
        );
        std::fs::remove_file(file).unwrap();
    }
}
