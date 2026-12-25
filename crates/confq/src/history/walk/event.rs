//! The events that a walk finds.

use super::Scene;
use crate::history::names::PathId;
use crate::history::numbering::Numbering;
use crate::history::origin::Match;
use crate::history::repository::{CommitId, FileId};
use std::rc::Rc;

/// What a commit did to a value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
    /// It is new, but it was there before and was removed in between.
    CameBack,
    /// A key above it or the file has another name. This is a guess.
    Renamed,
    /// It was at another place of this or of another file. This is a guess.
    Moved,
    /// It was taken over from a file that stayed as it is. This is a guess.
    Copied,
    /// It was already there in the oldest commit that this copy of the repository has.
    Present,
    /// Only a comment at it is different.
    Comment,
}

impl ChangeKind {
    /// The word for people.
    pub fn word(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Changed => "changed",
            ChangeKind::Removed => "removed",
            ChangeKind::CameBack => "came back",
            ChangeKind::Renamed => "renamed",
            ChangeKind::Moved => "moved",
            ChangeKind::Copied => "copied",
            ChangeKind::Present => "present",
            ChangeKind::Comment => "comment",
        }
    }
}

/// What was at a place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Piece {
    /// The value as programs read it, `None` for a map or a list.
    pub value: Option<String>,
    /// The value as it is written in the file, without its key.
    pub raw: String,
    /// The type in short, such as `str`, `int`, `map` or `seq`.
    pub type_name: String,
    /// How many single values are there.
    pub values: usize,
    /// The first line, counted from 1.
    pub line: usize,
    /// All lines, only if they were asked for.
    pub lines: String,
    /// It is from a `.env` file, so it has no value and no lines.
    pub is_hidden: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Before {
    pub(crate) file: FileId,
    /// With the numbers that entries without a name have in the newer version.
    pub(super) path: PathId,
    /// With the numbers of that version.
    pub(crate) shown: PathId,
    pub(super) numbering: Rc<Numbering>,
    pub(crate) matching: Match,
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub(crate) commit: CommitId,
    /// The file through which the commit was found.
    pub(crate) seen_in: FileId,
    /// The file of the path. A value that was lost on its way has the older one.
    pub(crate) file: FileId,
    pub(crate) kind: ChangeKind,
    /// With the numbers that entries without a name have in this commit.
    pub(super) path: PathId,
    /// The path for people. Of a removed value it is the one in the version before.
    pub(crate) shown: PathId,
    /// The path of today, only in the overview.
    pub(crate) today: Option<PathId>,
    /// A list in which only the place says which entry it was, with its name of today.
    pub(crate) list: Option<PathId>,
    pub(crate) old: Option<Piece>,
    pub(crate) new: Option<Piece>,
    pub(crate) before: Option<Before>,
    /// Where a removed part went in the same commit.
    pub(crate) after: Option<Before>,
    /// A new name around a value that was not there. It is listed only if the value came back.
    pub(super) is_hidden: bool,
    /// The list entries that got other numbers in this commit, for each file before it. Such an event is never listed.
    pub(super) numberings: Vec<(FileId, Rc<Numbering>)>,
}

/// An event with the same key is listed only once.
pub(super) type EventKey = (CommitId, FileId, PathId, ChangeKind);

impl Event {
    /// In the overview each value of today counts.
    pub(super) fn key(&self) -> EventKey {
        (self.commit, self.file, self.today.unwrap_or(self.path), self.kind)
    }
}

pub(super) fn event(scene: &Scene, kind: ChangeKind, path: PathId) -> Event {
    Event {
        commit: scene.commit,
        seen_in: scene.file,
        file: scene.file,
        kind,
        path,
        shown: path,
        today: None,
        list: None,
        old: None,
        new: None,
        before: None,
        after: None,
        is_hidden: false,
        numberings: Vec::new(),
    }
}
