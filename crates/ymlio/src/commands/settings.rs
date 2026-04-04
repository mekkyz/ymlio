//! `get` and `set` for files with a `key = value` on each line.

use super::changes::{Request, Work};
use super::wants_json;
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{Source, settle};
use crate::output::{print_text, say, say_notes};
use crate::places::Wanted;
use crate::preview::Changes;
use crate::writing::{save, save_unseen};
use ymlio_core::{Path, SetOptions, Settings};

/// The file if its name and its text belong to one of these files.
pub(super) fn read(call: &Call, name: &str) -> Result<Option<(Source, Settings)>> {
    if Settings::of(name, "").is_none() || !std::path::Path::new(name).is_file() {
        return Ok(None);
    }
    let source = Source::read(call, name)?;
    let settings = Settings::of(name, &source.text);
    Ok(settings.map(|settings| (source, settings)))
}

pub(super) fn get(call: &Call, (source, settings): (&Source, Settings), wanted: &Wanted) -> Result<Answer> {
    refuse_options(call, &["path-only"])?;
    if wants_json(call)? {
        return Err(no_json());
    }
    let in_file = |problem| Failure::from(problem).in_file(source.shown_name());
    let (value, notes) = settings.get(&source.text, &path_of(wanted)?).map_err(in_file)?;
    say_notes(source.shown_name(), &notes);
    print_text(&format!("{value}\n"))?;
    Ok(Answer::Fine)
}

/// Makes all changes or none. The lines of `.env` are never shown, because most of them are passwords.
pub(super) fn set(call: &Call, name: &str, request: &Request) -> Result<Option<Answer>> {
    let Some((source, settings)) = read(call, name)? else {
        return Ok(None);
    };
    refuse_options(call, &["yaml", "tag", "all-documents"])?;
    if request.has_json {
        return Err(no_json());
    }
    if !request.is_trial {
        settle(name)?;
    }
    let SetOptions { creates_path, .. } = request.options;
    let (mut text, mut notes, mut changed) = (source.text.clone(), Vec::new(), Vec::new());
    for work in &request.steps {
        let Work::Set { wanted, value } = work else { continue };
        let path = path_of(wanted)?;
        let done = settings.set(&text, &path, value, creates_path);
        let (after, new_notes) = done.map_err(|problem| Failure::from(problem).in_file(name))?;
        if after != text {
            changed.push(path.to_string());
        }
        notes.extend(new_notes);
        text = after;
    }
    say_notes(name, &notes);
    match (settings, request.is_trial) {
        (Settings::Env, true) if !changed.is_empty() => {
            say(format!(
                "dry run, nothing was written, {} would change",
                changed.join(", ")
            ));
        }
        (Settings::Env, false) => save_unseen(name, &source.text, &text)?,
        (_, true) => Changes::new(&source.text, &text).print(name)?,
        (_, false) => save(name, &source.text, &text)?,
    }
    Ok(Some(Answer::Fine))
}

fn refuse_options(call: &Call, options: &[&str]) -> Result<()> {
    let choices = ["where", "without", "document"].into_iter();
    let choice = choices.filter(|name| !call.values(name).is_empty());
    let switches = options.iter().copied().filter(|name| call.has(name));
    match choice.chain(switches).next() {
        Some(option) => {
            let message = format!(
                "--{} does not work with this kind of file",
                option.trim_end_matches("-only")
            );
            Err(Failure::wrong_use(message))
        }
        None => Ok(()),
    }
}

fn no_json() -> Failure {
    Failure::wrong_use("--format json does not work with this kind of file")
}

fn path_of(wanted: &Wanted) -> Result<Path> {
    let path = wanted.address().and_then(|address| address.to_string().parse().ok());
    path.ok_or_else(|| Failure::wrong_use("this kind of file has only names such as PORT or server.port"))
}
