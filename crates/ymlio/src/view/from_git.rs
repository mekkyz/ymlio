//! The older values of an entry, as the history in git has them.

use super::past::{Past, PastChange, PastCommit, PastQuestion};
use crate::history::{Change, Commit, Piece, Place, Request, history};
use ymlio_core::Result;

/// Finds the older values in the repository of the file.
pub(super) fn from_git(question: &PastQuestion) -> Result<Past> {
    let request = Request {
        file: question.file.to_string_lossy().into_owned(),
        path: Some(question.path.clone()).filter(|path| !path.is_empty()),
        document: question.document.map(|number| (number + 1).to_string()),
        ..Request::default()
    };
    let report = history(&request)?;
    let changes = report.changes.iter().map(|change| past_change(change, &report.place));
    Ok(Past {
        changes: changes.collect(),
        notes: report.notes,
    })
}

fn past_change(change: &Change, today: &Place) -> PastChange {
    let value = |piece: &Option<Piece>| piece.as_ref().map(|piece| piece.raw.clone());
    let origin = change.from.as_ref().map(|guess| &guess.place);
    let place = origin.or(Some(&change.place)).filter(|place| *place != today);
    PastChange {
        commit: change.commit.as_deref().map(past_commit),
        kind: change.kind.word().into(),
        old: value(&change.old),
        new: value(&change.new),
        place: place.map(|place| {
            // the same file does not need its name
            let file = Some(&place.file).filter(|file| **file != today.file);
            file.map_or(place.path.clone(), |file| format!("{file} {}", place.path))
        }),
    }
}

fn past_commit(commit: &Commit) -> PastCommit {
    PastCommit {
        id: commit.id.clone(),
        author: commit.author.clone().unwrap_or_default(),
        date: commit.date.clone().unwrap_or_default(),
        subject: commit.subject.clone(),
    }
}
