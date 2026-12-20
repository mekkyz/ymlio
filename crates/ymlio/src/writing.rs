//! Writing files for the commands, with Ctrl-C and with words on what happened.

use crate::failure::{Failure, Result};
use crate::files::{self, Action, Options, Outcome, Planned};
use crate::output::{say, say_note};
use crate::preview::Changes;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
const STOPPING: &[i32] = &[
    signal_hook::consts::SIGINT,
    signal_hook::consts::SIGTERM,
    signal_hook::consts::SIGHUP,
];
#[cfg(not(unix))]
const STOPPING: &[i32] = &[signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM];

/// Becomes true with one of these signals, which do not end the program any more then.
pub(crate) fn listen(signals: &[i32]) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    for signal in signals {
        // without it the signal works like a kill, and the next run repairs the folder
        let _ = signal_hook::flag::register(*signal, Arc::clone(&flag));
    }
    flag
}

/// Writes all files below a folder or none of them, also after Ctrl-C.
pub(crate) fn write_all(folder: &Path, planned: Vec<Planned>, options: &Options) -> Result<Outcome> {
    let stop = listen(STOPPING);
    let options = Options {
        stop: Some(&stop),
        ..*options
    };
    let outcome = files::write(folder, planned, &options)?;
    for note in &outcome.notes {
        say_note(&note.message);
    }
    Ok(outcome)
}

/// Writes one file that the person named. `made_from` is what it held when the command read it.
pub(crate) fn write_named(name: &str, content: &str, made_from: Option<&[u8]>, options: &Options) -> Result<Action> {
    let stop = listen(STOPPING);
    let options = Options {
        stop: Some(&stop),
        ..*options
    };
    let made_from = made_from.map(<[u8]>::to_vec);
    let outcome = files::write_file(Path::new(name), content.as_bytes().to_vec(), made_from, &options)?;
    for note in &outcome.notes {
        say_note(&note.message);
    }
    Ok(outcome.files.first().map_or(Action::Unchanged, |file| file.action))
}

/// Writes the new text of a file and says what is different now.
pub(crate) fn save(name: &str, before: &str, after: &str) -> Result<()> {
    let options = Options {
        force: true,
        ..Options::default()
    };
    write_named(name, after, Some(before.as_bytes()), &options)?;
    say_saved(name, before, after);
    Ok(())
}

pub(crate) fn say_saved(name: &str, before: &str, after: &str) {
    if before == after {
        say(format!("{name} stays as it is, nothing is different"));
        return;
    }
    let changes = Changes::new(before, after);
    changes.show_to_person();
    say(format!("changed {name} ({})", changes.summary()));
}

/// The word for what happened to a file.
pub(crate) fn past(action: Action) -> &'static str {
    match action {
        Action::Create => "created",
        Action::Overwrite => "changed",
        Action::Remove => "removed",
        Action::Unchanged => "unchanged",
    }
}

/// New files get no more readers than the files they come from.
pub(crate) fn private_mode<'name>(names: impl IntoIterator<Item = &'name str>) -> u32 {
    names
        .into_iter()
        .fold(0o644, |mode, name| mode & (mode_of(name) | 0o600))
}

#[cfg(unix)]
fn mode_of(name: &str) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    let file = std::fs::metadata(name).ok().filter(std::fs::Metadata::is_file);
    file.map_or(0o644, |file| file.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn mode_of(_name: &str) -> u32 {
    0o644
}

/// Tells that the person stopped the program, as long as nothing is written.
pub(crate) fn check_stopped(stop: &AtomicBool, name: &str) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(Failure::new(format!("stopped, {name} stays as it is")))
    } else {
        Ok(())
    }
}
