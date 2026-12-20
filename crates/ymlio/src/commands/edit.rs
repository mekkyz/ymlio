//! `ymlio edit`: one part in an editor.

use super::get::needs_file;
use super::{Entry, Group, path_word, yaml_file};
use crate::broken;
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{self, Options};
use crate::input::{Source, explain, settle, shown_name};
use crate::output::{Ink, say, say_line, say_notes};
use crate::places::{Choice, Named, Wanted};
use crate::writing::{check_stopped, listen, say_saved, write_named};
use clap::Command;
use signal_hook::consts::SIGINT;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path as Folder, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;
use ymlio_core::{Editor, Path, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "edit",
    group: Some(Group::Change),
    line: "open one part in your editor",
    summary: "Open one part in your editor and put it back",
    text: "
Lines that you do not change stay the same.

The editor is the one in $VISUAL or $EDITOR. An editor with its own window has to
wait, for example EDITOR=\"code --wait\". If the text is not valid YAML, you can
edit it again or give up. FILE is only written when everything fits. If FILE was
changed in the meantime, it stays as it is and your text is kept in a file next
to it.

FILE:LINE is the value in this line. If several documents (---) have the path,
--document chooses one. In a template (Helm, Jinja), only parts without a
template action can be edited.",
    usage: "FILE PATH [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio edit compose.yml services.web
  ymlio edit compose.yml:4
  EDITOR=\"code --wait\" ymlio edit all.yml '\"database.yml\".production'
  ymlio edit k8s.yml metadata --document Pod/a",
    define,
    run,
};

const MOST_KEPT_TEXTS: usize = 1000;

#[cfg(unix)]
const ENDING: &[i32] = &[signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP];
#[cfg(not(unix))]
const ENDING: &[i32] = &[signal_hook::consts::SIGTERM];

fn define(command: Command) -> Command {
    Choice::flag(command.arg(yaml_file().help("The YAML file")).arg(path_word()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    needs_file(&named.file)?;
    let choice = Choice::of(call)?;
    let wanted = Wanted::of(call, &word, &named)?;
    settle(&named.file)?;
    let source = Source::read(call, &named.file)?;
    let tree = source.tree()?;
    let (document, path) = choice.one(call, &source, &tree, &wanted)?;
    let text = tree
        .edit_text(document, &path)
        .map_err(|problem| choice.explain(call, &source, &tree, &wanted, problem))?;
    // a file that cannot be written should not cost anybody an edited text
    let trial = Options {
        force: true,
        dry_run: true,
        ..Options::default()
    };
    write_named(&source.name, &format!("{}\n", source.text), None, &trial)?;
    let ending = listen(ENDING);
    // some editors use Ctrl-C for themselves, so it must not end the program
    let interrupt = listen(&[SIGINT]);
    let session = Session::start(&path, &text)?;
    edit(
        call,
        &source,
        &tree,
        (document, &path),
        &text,
        &session,
        &ending,
        &interrupt,
    )
}

#[expect(clippy::too_many_arguments, reason = "this is the state of one conversation")]
fn edit(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    text: &str,
    session: &Session,
    ending: &Arc<AtomicBool>,
    interrupt: &Arc<AtomicBool>,
) -> Result<Answer> {
    let name = &source.name;
    let stays = format!("{name} stays as it is");
    loop {
        let (edited, problem) = session.edit();
        if ending.load(Ordering::Relaxed) && !edited.is_empty() && edited != text.as_bytes() {
            let reason = check_stopped(ending, name).err().unwrap_or_default();
            return Err(keep_text(name, &edited, reason));
        }
        if let Some(problem) = problem {
            return Err(Failure::new(format!("{problem}, {stays}")));
        }
        if edited == text.as_bytes() {
            say(format!("nothing was edited, {stays}"));
            return Ok(Answer::Fine);
        }
        if edited.trim_ascii().is_empty() && !text.trim().is_empty() {
            return Err(Failure::new(format!("the text is empty, so {stays}"))
                .tip("'ymlio set' with null empties a value, and 'ymlio delete' removes it"));
        }
        let failure = match changed(source, tree, document, path, &edited) {
            Ok(changed) => return save(call, source, &edited, &changed),
            Err(failure) => failure,
        };
        for message in &failure.messages {
            say(&message.text);
            message
                .lines(Ink::for_messages())
                .iter()
                .for_each(|line| say_line(line));
        }
        interrupt.store(false, Ordering::Relaxed);
        match ask_again(&[ending, interrupt]) {
            Reply::Yes => {}
            Reply::No => return Err(Failure::new(format!("gave up, {stays}"))),
            Reply::Nothing => return Err(keep_text(name, &edited, Failure::new(stays))),
        }
    }
}

fn changed(source: &Source, tree: &Tree, document: usize, path: &Path, edited: &[u8]) -> Result<ymlio_core::Changed> {
    let edited = crate::input::decode("the edited text", edited)?;
    let mut editor = Editor::new(tree)?;
    editor.replace(document, path, edited).map_err(|problem| {
        let tree = ymlio_core::parse(edited);
        let is_syntax = tree.problems().first().is_some_and(|first| first.code == problem.code);
        let Some(mut broken) = broken::explain("", &tree).filter(|_| is_syntax) else {
            return Failure::from(problem).in_file(shown_name(&source.name));
        };
        broken.message = format!("this is not valid YAML: {}", broken.message);
        Failure::from(broken)
    })?;
    Ok(editor.finish()?)
}

fn save(call: &Call, source: &Source, edited: &[u8], changed: &ymlio_core::Changed) -> Result<Answer> {
    let name = &source.name;
    let now = match fs::read(name) {
        Ok(now) => now,
        Err(error) => return Err(keep_text(name, edited, explain(call, name, &error))),
    };
    if now != source.text.as_bytes() {
        let reason = format!("{name} was changed in the meantime and stays as it is now");
        return Err(keep_text(name, edited, Failure::new(reason)));
    }
    let options = Options {
        force: true,
        ..Options::default()
    };
    if let Err(failure) = write_named(name, &changed.text, Some(source.text.as_bytes()), &options) {
        return Err(keep_text(name, edited, failure));
    }
    let tree = ymlio_core::parse(&changed.text);
    say_notes(name, &super::changes::plain_notes(&tree, changed.notes.clone()));
    say_saved(name, &source.text, &changed.text);
    Ok(Answer::Fine)
}

/// Saves the edited text next to the file, readable only for its owner. The text has to come out somewhere.
fn keep_text(name: &str, edited: &[u8], mut reason: Failure) -> Failure {
    let options = Options {
        new_mode: 0o600,
        ..Options::default()
    };
    let names = (1..=MOST_KEPT_TEXTS).map(|number| match number {
        1 => format!("{name}.edited"),
        _ => format!("{name}.edited-{number}"),
    });
    let mut free = names.filter(|kept| fs::symlink_metadata(kept).is_err());
    let written = free.next().map(|kept| {
        let result = files::write_file(Folder::new(&kept), edited.to_vec(), None, &options);
        result.map(|_| kept)
    });
    match written {
        Some(Ok(kept)) => {
            if let Some(message) = reason.messages.last_mut() {
                message.text.push_str(&format!(", your text is in {kept}"));
            }
        }
        other => {
            say_line("your text could not be saved, so here it is:");
            say(String::from_utf8_lossy(edited));
            if let Some(Err(problems)) = other {
                reason.messages.append(&mut Failure::from(problems).messages);
            }
        }
    }
    reason
}

/// An editor with its private file in the folder for temporary files.
struct Session {
    editor: String,
    folder: PathBuf,
    file: PathBuf,
}

impl Session {
    fn start(path: &Path, text: &str) -> Result<Session> {
        let editor = find_editor()?;
        let wrong = |error: std::io::Error| Failure::new(format!("no temporary file for the editor: {error}"));
        let folder = private_folder().map_err(wrong)?;
        let file = folder.join(file_name(path));
        let session = Session { editor, folder, file };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options
            .open(&session.file)
            .and_then(|mut file| file.write_all(text.as_bytes()));
        written.map_err(wrong)?;
        Ok(session)
    }

    /// The saved text, also if the editor ended with an error.
    fn edit(&self) -> (Vec<u8>, Option<String>) {
        let status = editor_command(&self.editor, &self.file).status();
        let edited = fs::read(&self.file);
        let problem = match &status {
            Ok(status) if status.success() => edited
                .as_ref()
                .err()
                .map(|error| format!("the edited text cannot be read: {error}")),
            Ok(status) => Some(format!(
                "the editor {} ended with an error ({})",
                self.editor,
                in_words(*status)
            )),
            Err(error) => Some(format!("the editor {} ended with an error ({error})", self.editor)),
        };
        (edited.unwrap_or_default(), problem)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.folder) {
            let folder = self.folder.display();
            say(format!(
                "the temporary folder {folder} could not be removed, remove it yourself: {error}"
            ));
        }
    }
}

fn in_words(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => status.to_string(),
    }
}

/// A new folder that only this user can open.
fn private_folder() -> std::io::Result<PathBuf> {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut last = std::io::Error::other("no free name was found");
    for _ in 0..100 {
        let random = RandomState::new().build_hasher().finish();
        let folder = std::env::temp_dir().join(format!("ymlio-{random:016x}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        #[cfg(not(unix))]
        builder.recursive(false);
        match builder.create(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

/// Shows the path in the title of the editor.
fn file_name(path: &Path) -> String {
    const LONGEST: usize = 60;
    let path = path.to_string();
    let words = path.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_');
    let name = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-");
    let name: String = name.chars().take(LONGEST).collect();
    format!("{}.yml", if name.is_empty() { "document" } else { &name })
}

fn find_editor() -> Result<String> {
    let named = ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|variable| std::env::var(variable).ok());
    if let Some(editor) = named
        .map(|editor| editor.trim().to_string())
        .find(|editor| !editor.is_empty())
    {
        return Ok(editor);
    }
    let usual: &[&str] = if cfg!(windows) {
        &["notepad.exe"]
    } else {
        &["editor", "nano", "vi"]
    };
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let is_there = |name: &&&str| std::env::split_paths(&folders).any(|folder| is_program(&folder.join(name)));
    match usual.iter().find(is_there) {
        Some(editor) => Ok((*editor).to_string()),
        None => Err(Failure::new(
            "no editor was found, set one, for example: export EDITOR=nano",
        )),
    }
}

#[cfg(unix)]
fn is_program(file: &Folder) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(file: &Folder) -> bool {
    file.is_file()
}

/// The shell reads the setting, as for git, so that options and quotes work.
#[cfg(unix)]
fn editor_command(editor: &str, file: &Folder) -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command.arg("-c").arg(format!("{editor} \"$@\"")).arg(editor).arg(file);
    command
}

#[cfg(not(unix))]
fn editor_command(editor: &str, file: &Folder) -> std::process::Command {
    // a path with spaces and without quotes
    let words = if is_program(Folder::new(editor)) {
        vec![editor.to_string()]
    } else {
        split_words(editor)
    };
    let (program, options) = words
        .split_first()
        .map_or((editor, &[][..]), |(first, rest)| (first.as_str(), rest));
    let mut command = std::process::Command::new(program);
    command.args(options).arg(file);
    command
}

/// Splits a command at its spaces, but not inside double quotes.
#[cfg(any(not(unix), test))]
fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut is_quoted = false;
    for letter in text.chars() {
        match letter {
            '"' => {
                is_quoted = !is_quoted;
                word.get_or_insert_default();
            }
            ' ' if !is_quoted => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

enum Reply {
    Yes,
    No,
    /// The input is at its end, or the person stopped the program.
    Nothing,
}

/// Waits for an answer, for the end of the input or for a signal.
fn ask_again(signals: &[&Arc<AtomicBool>]) -> Reply {
    let (sender, receiver) = channel();
    std::thread::spawn(move || sender.send(read_reply()));
    loop {
        match receiver.recv_timeout(Duration::from_millis(20)) {
            Ok(reply) => return reply,
            Err(RecvTimeoutError::Disconnected) => return Reply::Nothing,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if signals.iter().any(|signal| signal.load(Ordering::Relaxed)) {
            say_line("");
            return Reply::Nothing;
        }
    }
}

fn read_reply() -> Reply {
    loop {
        let mut messages = std::io::stderr().lock();
        let _ = write!(messages, "Edit again? [Y/n] ").and_then(|()| messages.flush());
        drop(messages);
        let (line, is_end) = read_line();
        match line.trim().to_lowercase().as_str() {
            "y" | "yes" => return Reply::Yes,
            "n" | "no" => return Reply::No,
            "" if !is_end => return Reply::Yes,
            _ => {}
        }
        if is_end {
            say_line("");
            return Reply::Nothing;
        }
    }
}

/// Takes no byte more than the line, the rest belongs to the editor. The second value is true at the end of the input.
fn read_line() -> (String, bool) {
    let mut line = Vec::new();
    let Ok(mut input) = unbuffered_input() else {
        return (String::new(), true);
    };
    let mut letter = [0_u8; 1];
    loop {
        match input.read(&mut letter) {
            Ok(0) | Err(_) => return (String::from_utf8_lossy(&line).into_owned(), true),
            Ok(_) if letter == *b"\n" => return (String::from_utf8_lossy(&line).into_owned(), false),
            Ok(_) => line.extend(letter),
        }
    }
}

#[cfg(unix)]
fn unbuffered_input() -> std::io::Result<fs::File> {
    use std::os::fd::AsFd;
    Ok(fs::File::from(std::io::stdin().as_fd().try_clone_to_owned()?))
}

#[cfg(windows)]
fn unbuffered_input() -> std::io::Result<fs::File> {
    use std::os::windows::io::AsHandle;
    Ok(fs::File::from(std::io::stdin().as_handle().try_clone_to_owned()?))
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
            assert_eq!(file_name(&path.parse().unwrap()), expected);
        }
        assert_eq!(file_name(&"x".repeat(99).parse().unwrap()).len(), 64);
    }

    #[test]
    fn an_editor_is_split_at_its_spaces() {
        for (text, expected) in [
            ("notepad", vec!["notepad"]),
            ("code  --wait ", vec!["code", "--wait"]),
            (r#""C:\Program Files\x" -n"#, vec![r"C:\Program Files\x", "-n"]),
            (r#"emacsclient -a "" "a b"c"#, vec!["emacsclient", "-a", "", "a bc"]),
        ] {
            assert_eq!(split_words(text), expected);
        }
    }
}
