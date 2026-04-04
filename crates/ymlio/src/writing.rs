//! Writes files for the commands, stops at Ctrl-C and says what happened.

use crate::failure::{Failure, Result};
use crate::files::{self, Action, Options, Outcome, Planned};
use crate::input::is_inside;
use crate::output::{say, say_messages, say_note};
use crate::preview::Changes;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
pub(crate) const STOPPING: &[i32] = &[
    signal_hook::consts::SIGINT,
    signal_hook::consts::SIGTERM,
    signal_hook::consts::SIGHUP,
];
#[cfg(not(unix))]
pub(crate) const STOPPING: &[i32] = &[signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM];

/// Becomes true with one of these signals, which then no longer end the program.
pub(crate) fn listen(signals: &[i32]) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    for signal in signals {
        // if this fails, the signal works like a kill, and the next run repairs the folder
        let _ = signal_hook::flag::register(*signal, Arc::clone(&flag));
    }
    flag
}

/// Writes all files or none, also after Ctrl-C.
pub(crate) fn write_all(folder: &Path, planned: Vec<Planned>, options: &Options) -> Result<Outcome> {
    let stop = listen(STOPPING);
    let options = Options {
        stop: Some(&stop),
        ..*options
    };
    let outcome = files::write(folder, planned, &options)?;
    say_messages(&outcome.notes);
    if !outcome.is_unchanged() {
        say_where_it_is(folder, "the files are there");
    }
    Ok(outcome)
}

/// Writes a named file. `made_from` is what it held when the command read it.
pub(crate) fn write_named(
    name: &str,
    content: impl AsRef<[u8]>,
    made_from: Option<&[u8]>,
    options: &Options,
) -> Result<Action> {
    let stop = listen(STOPPING);
    let options = Options {
        stop: Some(&stop),
        ..*options
    };
    let made_from = made_from.map(<[u8]>::to_vec);
    let outcome = files::write_file(Path::new(name), content.as_ref().to_vec(), made_from, &options)?;
    say_messages(&outcome.notes);
    if !outcome.is_unchanged() && !options.dry_run {
        say_where_it_is(Path::new(name), "the file is there");
    }
    Ok(outcome.files.first().map_or(Action::Unchanged, |file| file.action))
}

/// Names the real place if a link leads out of the current folder.
fn say_where_it_is(place: &Path, end: &str) {
    let real = |place: &Path| std::fs::canonicalize(place).ok();
    if !is_inside(place) {
        return;
    }
    if let (Some(real), Some(here)) = (real(place), real(Path::new(".")))
        && !real.starts_with(here)
    {
        say_note(format!(
            "{} leads through a link to {}, {end}",
            place.display(),
            real.display()
        ));
    }
}

pub(crate) fn save(name: &str, before: &str, after: &str) -> Result<()> {
    let options = Options {
        force: true,
        ..Options::default()
    };
    write_named(name, after, Some(before.as_bytes()), &options)?;
    say_saved(name, before, after);
    Ok(())
}

/// The same without the changed lines, because they can be passwords.
pub(crate) fn save_unseen(name: &str, before: &str, after: &str) -> Result<()> {
    if before == after {
        say_saved(name, before, after);
        return Ok(());
    }
    let options = Options {
        force: true,
        ..Options::default()
    };
    write_named(name, after, Some(before.as_bytes()), &options)?;
    say(format!("changed {name} ({})", Changes::new(before, after).summary()));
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

pub(crate) fn past(action: Action) -> &'static str {
    match action {
        Action::Create => "created",
        Action::Overwrite => "changed",
        Action::Unchanged => "unchanged",
    }
}

/// The mode for new files: nobody can read more than in the old ones.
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

pub(crate) fn check_stopped(stop: &AtomicBool, name: &str) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(Failure::new(format!("stopped, {name} stays as it is")))
    } else {
        Ok(())
    }
}
