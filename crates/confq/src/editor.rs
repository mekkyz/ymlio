//! Opens a text in the user's editor, in a private folder.

use std::fs;
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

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

pub(crate) struct Edited {
    /// What was saved, also if there was a problem.
    pub(crate) text: Vec<u8>,
    pub(crate) problem: Option<String>,
}

pub(crate) fn find() -> Option<String> {
    let named = ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|variable| std::env::var(variable).ok());
    let named = named.map(|editor| editor.trim().to_string());
    if let Some(editor) = named.into_iter().find(|editor| !editor.is_empty()) {
        return Some(editor);
    }
    let usual: &[&str] = if cfg!(windows) {
        &["notepad.exe"]
    } else {
        &["editor", "nano", "vi"]
    };
    let is_there = |name: &&&str| in_path(name).is_some();
    usual.iter().find(is_there).map(|editor| (*editor).to_string())
}

/// Editors show this name, so it says which part is open. The ending gives them the right colours.
pub(crate) fn file_name(path: &confq_core::Path, is_json: bool) -> String {
    const LONGEST: usize = 60;
    let path = path.to_string();
    let words = path.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_');
    let name = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-");
    let name: String = name.chars().take(LONGEST).collect();
    let name = if name.is_empty() { "document" } else { &name };
    format!("{name}.{}", if is_json { "json" } else { "yml" })
}

/// A text in a private folder of its own, so that backups of the editor are private too and go with it.
pub(crate) struct PrivateFile {
    folder: PathBuf,
    file: PathBuf,
}

impl PrivateFile {
    pub(crate) fn new(name: &str, content: impl AsRef<[u8]>) -> Result<PrivateFile> {
        let folder = private_folder()?;
        let file = folder.join(name);
        let private = PrivateFile { folder, file };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&private.file)?.write_all(content.as_ref())?;
        Ok(private)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn path(&self) -> &Path {
        &self.file
    }

    /// Waits until the editor ends. `line` counts from 1.
    pub(crate) fn edit(&self, editor: &str, line: usize) -> Edited {
        let words = words_of(editor);
        let name = words.first().map(|program| Path::new(program).file_stem());
        let name = name.flatten().unwrap_or_default().to_string_lossy();
        let start = (line > 1 && KNOW_LINES.contains(&name.as_ref())).then(|| format!("+{line}"));
        let run = |mut command: Command| command.args(&start).arg(&self.file).status();
        let status = match run(command(editor)) {
            // the shell may still know it, for example as a function
            #[cfg(unix)]
            Err(error) if error.kind() == ErrorKind::NotFound => run(in_shell(editor)),
            status => status,
        };
        let text = fs::read(&self.file);
        let problem = match &status {
            Ok(status) if status.success() => text
                .as_ref()
                .err()
                .map(|error| format!("the edited text cannot be read: {error}")),
            // the shell found no such program
            Ok(status) if cfg!(unix) && status.code() == Some(127) => Some(not_found(editor)),
            Ok(status) => Some(format!(
                "the editor \"{editor}\" ended with an error ({})",
                in_words(*status)
            )),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(not_found(editor)),
            Err(error) => Some(format!("the editor \"{editor}\" does not start ({error})")),
        };
        Edited {
            text: text.unwrap_or_default(),
            problem,
        }
    }

    pub(crate) fn remove(&self) -> Result<()> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

fn private_folder() -> Result<PathBuf> {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut last = Error::other("no free name was found");
    for _ in 0..100 {
        let random = RandomState::new().build_hasher().finish();
        let folder = std::env::temp_dir().join(format!("confq-{random:016x}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        #[cfg(not(unix))]
        builder.recursive(false);
        match builder.create(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

fn not_found(editor: &str) -> String {
    format!("the editor \"{editor}\" was not found")
}

fn in_words(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => status.to_string(),
    }
}

fn in_path(name: &str) -> Option<PathBuf> {
    let has_folder = name.contains('/') || cfg!(windows) && name.contains('\\');
    let folders: Vec<PathBuf> = if has_folder {
        vec![PathBuf::new()]
    } else {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
    };
    // VS Code has a file code for other systems beside its code.cmd
    let endings: &[&str] = match Path::new(name).extension() {
        None if cfg!(windows) => &[".exe", ".com", ".cmd", ".bat"],
        _ => &[""],
    };
    let places = folders
        .iter()
        .flat_map(|folder| endings.iter().map(move |ending| folder.join(format!("{name}{ending}"))));
    places.into_iter().find(|place| is_program(place))
}

#[cfg(unix)]
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(file: &Path) -> bool {
    file.is_file()
}

/// Starts the editor without a shell if possible, because then Ctrl-C only reaches the editor.
#[cfg(unix)]
fn command(editor: &str) -> Command {
    let is_plain = |letter: char| letter.is_alphanumeric() || " ._-/+".contains(letter);
    let mut words = editor.split(' ').filter(|word| !word.is_empty());
    if editor.chars().all(is_plain)
        && let Some(program) = words.next()
    {
        let mut command = Command::new(program);
        command.args(words);
        return command;
    }
    in_shell(editor)
}

#[cfg(unix)]
fn in_shell(editor: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!("{editor} \"$@\"")).arg(editor);
    command
}

#[cfg(not(unix))]
fn command(editor: &str) -> Command {
    // a path with spaces and without quotes
    let words = match in_path(editor) {
        Some(_) => vec![editor.to_string()],
        None => words_of(editor),
    };
    let (program, options) = words
        .split_first()
        .map_or((editor, &[][..]), |(first, rest)| (first.as_str(), rest));
    let mut command = Command::new(in_path(program).unwrap_or_else(|| program.into()));
    command.args(options);
    command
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
            '"' => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            '\'' if !cfg!(windows) => {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_shows_the_path() {
        for (path, expected) in [
            ("services.web", "services-web.yml"),
            ("a[0].b", "a-0-b.yml"),
            ("", "document.yml"),
            ("\"../x y\"", "x-y.yml"),
        ] {
            assert_eq!(file_name(&path.parse().unwrap(), false), expected);
        }
        assert_eq!(file_name(&"x".repeat(99).parse().unwrap(), false).len(), 64);
        assert_eq!(file_name(&"services.web".parse().unwrap(), true), "services-web.json");
    }

    #[test]
    fn a_command_is_split_into_words() {
        for (command, expected) in [
            ("vi", vec!["vi"]),
            (" code  --wait ", vec!["code", "--wait"]),
            (r#""C:\Program Files\x" -n"#, vec![r"C:\Program Files\x", "-n"]),
            (r#"emacsclient -a "" "a b"c"#, vec!["emacsclient", "-a", "", "a bc"]),
        ] {
            assert_eq!(words_of(command), expected);
        }
        #[cfg(unix)]
        assert_eq!(
            words_of("\"/my tools/vi\" -c 'set ai'"),
            ["/my tools/vi", "-c", "set ai"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_private_and_gone_afterwards() {
        use std::os::unix::fs::PermissionsExt;
        let file = PrivateFile::new("web.yml", "a: 1\n").unwrap();
        let rights = |place: &Path| fs::metadata(place).unwrap().permissions().mode() & 0o777;
        assert_eq!((rights(&file.folder), rights(&file.file)), (0o700, 0o600));
        let edited = file.edit("sh -c 'cp \"$1\" \"$1~\"; echo b: 2 >> \"$1\"' sh", 1);
        assert_eq!((edited.text.as_slice(), edited.problem), (&b"a: 1\nb: 2\n"[..], None));
        let folder = file.folder.clone();
        drop(file);
        assert!(!folder.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_saved_text_comes_back_also_from_an_editor_that_fails() {
        let file = PrivateFile::new("web.yml", "a: 1\n").unwrap();
        let edited = file.edit("sh -c 'echo b: 2 >> \"$1\"; exit 1' sh", 1);
        assert_eq!(edited.text, b"a: 1\nb: 2\n");
        assert!(edited.problem.unwrap().ends_with("ended with an error (exit status 1)"));
        for editor in ["no-such-editor", "no-such-editor 'x'"] {
            let problem = file.edit(editor, 1).problem.unwrap();
            assert_eq!(problem, format!("the editor \"{editor}\" was not found"));
        }
    }

    /// VS Code brings such a pair of files along.
    #[cfg(windows)]
    #[test]
    fn windows_finds_a_command_by_its_usual_name() {
        let tools = PrivateFile::new("code", "#!/bin/sh\n").unwrap();
        fs::write(tools.folder().join("code.cmd"), "@(echo b: x)>>%2\r\n").unwrap();
        let file = PrivateFile::new("web.yml", "a: 1\n").unwrap();
        let edited = file.edit(&format!("\"{}\" --wait", tools.folder().join("code").display()), 1);
        assert_eq!(edited.problem, None);
        assert_eq!(
            String::from_utf8(edited.text).unwrap().replace('\r', ""),
            "a: 1\nb: x\n"
        );
    }
}
