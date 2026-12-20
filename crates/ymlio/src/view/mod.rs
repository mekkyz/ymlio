//! The interactive view of one file: its tree on the left, its text on the right, and both follow each other.
//!
//! Every change goes through the library, with its proof and the second opinion, and nothing is written before somebody has
//! seen the changed lines. A text that is long is read and changed in a thread of its own, so that typing never waits.
//!
//! The program opens it with [`open`], and lets somebody choose a file with [`choose()`]. Whether there is a person to talk
//! to says [`has_person`]: a script never meets the view.

mod app;
mod area;
mod choose;
mod commands;
mod editor;
mod engine;
mod field;
mod from_git;
mod keys;
mod look;
mod mouse;
mod outline;
mod parts;
mod past;
mod pen;
mod plain;
mod review;
mod search;
mod session;
mod terminal;
#[cfg(test)]
mod tests;
mod theme;
#[cfg(any(test, fuzzing))]
mod wild;

pub use past::{History, Past, PastChange, PastCommit, PastQuestion};
pub use theme::Colours;

use crate::files::StoppedRuns;
use session::{Session, Tone};
use std::io::{Read, stdin, stdout};
use std::path::{Path, PathBuf};
use ymlio_core::{Problem, Result, text};

/// How somebody wants to see a file.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Questions and answers line by line, for screen readers and simple terminals.
    pub is_plain: bool,
    /// The terminal keeps the mouse for itself.
    pub without_mouse: bool,
    /// Which colours are used.
    pub colours: Colours,
    /// The line where the view starts, the first one is 1.
    pub line: Option<usize>,
    /// The column in this line, the first one is 1.
    pub column: Option<usize>,
    /// Finds the older values for the key `h`. Without it the key only says that there is none.
    pub history: Option<History>,
}

impl Options {
    /// The usual way, with the older values from git.
    pub fn with_history() -> Options {
        Options {
            history: Some(from_git::from_git),
            ..Options::default()
        }
    }
}

/// One input of the fuzz target: keys, a line with four equal signs, and a text. The folder has to be there.
#[cfg(fuzzing)]
pub fn play(input: &[u8], folder: &Path) {
    let file = folder.join("shop.yml");
    wild::play_input(input, |text, keys| wild::play(text, keys, &file, Options::default()));
}

/// True if a person sits in front of a terminal. No terminal, or a build server, means a script, which never gets the view
/// and no questions either.
pub fn has_person() -> bool {
    crate::output::is_person_reading()
}

/// Questions and answers are also better for a terminal that can do nothing else. Who always wants them sets `YMLIO_PLAIN`.
fn is_plain(options: &Options) -> bool {
    let is_wanted = std::env::var("YMLIO_PLAIN").is_ok_and(|value| !value.is_empty() && value != "0");
    options.is_plain || is_wanted || std::env::var("TERM").is_ok_and(|terminal| terminal == "dumb")
}

/// Opens a file until somebody leaves it. The name `-` is standard input.
pub fn open(file: &Path, options: &Options) -> Result<()> {
    let is_input = file == Path::new("-");
    // what a stopped run left half done would be taken back with the first save
    let settled = if is_input {
        Ok(Vec::new())
    } else {
        StoppedRuns::new().take_back(file, &crate::files::Options::default())
    };
    let bytes = if is_input {
        let mut bytes = Vec::new();
        let read = stdin().lock().read_to_end(&mut bytes);
        read.map_err(|error| Problem::new("file-access", format!("standard input cannot be read: {error}"), ""))?;
        bytes
    } else {
        crate::files::read_file(file)?
    };
    let name = if is_input {
        "standard input".into()
    } else {
        file.display().to_string()
    };
    let text = text::decode(&bytes).map_err(|problem| Problem {
        message: format!("{name}: {}", problem.message),
        ..problem
    })?;
    let mut session = Session::new((!is_input).then(|| file.to_path_buf()), name, text.to_string())?;
    if let Some(line) = options.line {
        session.start_at(line, options.column);
    }
    let settled = settled.map_or_else(
        |problems| problems.0.first().map(|problem| problem.message.clone()),
        |notes| notes.first().map(|note| note.message.clone()),
    );
    if let Some(message) = settled {
        session.say(Tone::Warning, message);
    }
    if is_plain(options) {
        plain::run(session, options, &mut stdin().lock(), &mut stdout().lock())
    } else {
        app::run(session, options)
    }
    .map_err(|error| {
        let hint = "--plain works in every terminal";
        Problem::new("terminal", format!("this terminal cannot show the view: {error}"), hint)
    })
}

/// Lets somebody choose a YAML file below the current folder. Without one, or in the plain way, it prints what there is and
/// what to do next.
pub fn choose(options: &Options) -> Result<Option<PathBuf>> {
    let files = choose::files(Path::new("."));
    if files.is_empty() || is_plain(options) {
        print!("{}", choose::start_page(&files));
        return Ok(None);
    }
    choose::run(&files, options)
        .map_err(|error| Problem::new("terminal", format!("this terminal cannot show the files: {error}"), ""))
}
