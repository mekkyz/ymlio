//! The notes of a run, so that the next one can finish or take back what a killed one has begun.

use super::key::Key;
use super::name::{clean, escape, halves, is_git, is_run, unescape};
use std::fmt;

const HEADER: &str = "# This file is from ymlio. If no ymlio is running, one was stopped in the middle: the next run in this folder repairs it.\n\
     ymlio run 1\nstate ";

/// Shows that a content is still the same. It is no protection against somebody who wants to fool it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Fingerprint {
    pub(super) length: u64,
    number: u64,
}

impl Fingerprint {
    /// FNV-1a with 64 bits.
    pub(super) fn of(content: &[u8]) -> Fingerprint {
        let add = |number: u64, byte: &u8| (number ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        let number = content.iter().fold(0xcbf2_9ce4_8422_2325, add);
        Fingerprint {
            length: content.len() as u64,
            number,
        }
    }

    pub(super) fn read(text: &str) -> Option<Fingerprint> {
        let (length, number) = text.split_once(':')?;
        Some(Fingerprint {
            length: length.parse().ok()?,
            number: u64::from_str_radix(number, 16).ok()?,
        })
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{:016x}", self.length, self.number)
    }
}

/// How far a run is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum State {
    /// The notes are not complete, so nothing else was done.
    Writing,
    /// New and old copies are made, no file has changed yet.
    Planned,
    /// All copies are on the disk, the files get their new content one after the other.
    Ready,
    /// The old content comes back.
    Back,
    /// All files have their new content, only the copies are still there.
    Done,
}

impl State {
    /// Where the state stands in the notes.
    pub(super) const PLACE: u64 = HEADER.len() as u64;
    const ALL: [State; 5] = [State::Writing, State::Planned, State::Ready, State::Back, State::Done];

    /// All words have the same length, so one can replace another.
    pub(super) fn word(self) -> &'static str {
        match self {
            State::Writing => "writing",
            State::Planned => "planned",
            State::Ready => "ready  ",
            State::Back => "back   ",
            State::Done => "done   ",
        }
    }
}

/// One file of a run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Change {
    /// Belongs to the names of its copies.
    pub(super) number: usize,
    pub(super) name: String,
    /// `None` for a new file.
    pub(super) before: Option<Fingerprint>,
    pub(super) after: Fingerprint,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Journal {
    pub(super) run: String,
    pub(super) state: State,
    /// The folders that the run creates, the outer ones first.
    pub(super) folders: Vec<String>,
    pub(super) changes: Vec<Change>,
}

/// What a control file holds.
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Left {
    Nothing,
    Run(Journal),
    /// Somebody else wrote these notes, perhaps in a repository or an archive.
    Foreign(Journal),
    /// It is not from ymlio, or from another version.
    Unknown,
}

impl Journal {
    pub(super) fn text(&self) -> String {
        let mut text = format!("run {}\n", self.run);
        for folder in &self.folders {
            text.push_str(&format!("folder\t{}\n", escape(folder)));
        }
        for Change {
            number,
            name,
            before,
            after,
        } in &self.changes
        {
            text.push_str(&format!(
                "file\t{number}\t{}\t{after}\t{}\n",
                or_dash(before),
                escape(name)
            ));
        }
        let proof = Key::own().map_or(String::new(), |key| key.proof(&text));
        format!("{HEADER}{}\n{text}proof {proof}\n", State::Writing.word())
    }

    pub(super) fn read(content: &[u8]) -> Left {
        if HEADER.as_bytes().starts_with(content) {
            return Left::Nothing;
        }
        let Some(rest) = content.strip_prefix(HEADER.as_bytes()) else {
            return Left::Unknown;
        };
        if rest.starts_with(State::Writing.word().as_bytes()) || rest.len() <= State::Writing.word().len() {
            return Left::Nothing;
        }
        std::str::from_utf8(rest)
            .ok()
            .and_then(Journal::read_rest)
            .unwrap_or(Left::Unknown)
    }

    fn read_rest(rest: &str) -> Option<Left> {
        let (word, rest) = rest.split_once('\n')?;
        let state = State::ALL.into_iter().find(|state| state.word() == word)?;
        let (entries, proof) = rest.strip_suffix('\n')?.rsplit_once("\nproof ")?;
        let is_own = || Key::own().is_some_and(|key| key.proof(&format!("{entries}\n")) == proof);
        let mut lines = entries.split('\n');
        let run = lines.next()?.strip_prefix("run ").filter(|run| is_run(run))?.to_owned();
        let mut journal = Journal {
            run,
            state,
            folders: Vec::new(),
            changes: Vec::new(),
        };
        for line in lines {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["folder", name] => journal.folders.push(safe(name)?),
                ["file", number, before, after, name] => journal.changes.push(Change {
                    number: number.parse().ok()?,
                    name: safe(name)?,
                    before: not_dash(before)?,
                    after: Fingerprint::read(after)?,
                }),
                _ => return None,
            }
        }
        Some(if is_own() {
            Left::Run(journal)
        } else {
            Left::Foreign(journal)
        })
    }
}

/// A name that leads out of the folder or into the data of git never counts.
fn safe(name: &str) -> Option<String> {
    let name = unescape(name).filter(|name| !name.starts_with('/'))?;
    let (folder, last) = halves(&name);
    let is_safe = |part: &str| !matches!(part, "" | "." | "..") && !part.contains(['/', '\0']) && !is_git(part);
    let is_folder_safe = folder.is_empty() || clean(folder, cfg!(windows)).as_deref() == Ok(folder);
    (is_folder_safe && is_safe(last) && !(cfg!(windows) && clean(last, true).is_err())).then_some(name)
}

fn or_dash(fingerprint: &Option<Fingerprint>) -> String {
    fingerprint.map_or("-".into(), |fingerprint| fingerprint.to_string())
}

fn not_dash(text: &str) -> Option<Option<Fingerprint>> {
    if text == "-" {
        Some(None)
    } else {
        Fingerprint::read(text).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal() -> Journal {
        let print = |text: &str| Fingerprint::of(text.as_bytes());
        let change = |number, name: &str, before, after| Change {
            number,
            name: name.into(),
            before,
            after,
        };
        Journal {
            run: "0123456789abcdef".into(),
            state: State::Ready,
            folders: vec!["a".into(), "a/größe".into()],
            changes: vec![
                change(0, "a/größe/100%.yml", None, print("new")),
                change(2, "b.yml", Some(print("old")), print("")),
                // Windows has no such name
                change(
                    3,
                    if cfg!(windows) { "odd name" } else { "odd\nname\\" },
                    Some(print("old")),
                    print("new"),
                ),
            ],
        }
    }

    fn text_with(state: State) -> String {
        journal().text().replacen(State::Writing.word(), state.word(), 1)
    }

    #[test]
    fn notes_come_back_as_they_were() {
        for state in [State::Planned, State::Ready, State::Back, State::Done] {
            assert_eq!(
                Journal::read(text_with(state).as_bytes()),
                Left::Run(Journal { state, ..journal() })
            );
        }
        let place = State::PLACE as usize;
        assert_eq!(journal().text().get(place..place + 8), Some("writing\n"));
    }

    #[test]
    fn notes_that_are_not_complete_do_not_count() {
        let text = journal().text();
        for end in 0..=text.len() {
            if text.is_char_boundary(end) {
                assert_eq!(Journal::read(&text.as_bytes()[..end]), Left::Nothing, "{end}");
            }
        }
    }

    #[test]
    fn foreign_and_damaged_notes_are_noticed() {
        let good = text_with(State::Ready);
        for wrong in [
            "notes of somebody else\n".to_owned(),
            good.replace("run 1", "run 2"),
            good.replace("state ready  ", "state hello  "),
            good.replace("run 0123456789abcdef", "run ../../../../../x"),
            good.replace("folder\ta\n", "folder\t../a\n"),
            good.replace("folder\ta\n", "folder\t/a\n"),
            good.replace("\tb.yml", "\t../b.yml"),
            good.replace("\tb.yml", "\t.."),
            good.replace("\tb.yml", "\t%00"),
            good.replace("\tb.yml", "\t.git"),
            good.replace("\tb.yml", "\t.GIT/config"),
            good.replace("proof ", "proved "),
            good.replace("\tb.yml", "\ta/../../b.yml"),
            good.replace("\tb.yml", ""),
            good.replace("file\t2", "file\tx"),
            good.replace("\t0:cbf29ce484222325\tb.yml", "\t-\tb.yml"),
            good.replace("file\t2", "other\t2"),
            good.trim_end().to_owned(),
        ] {
            assert_ne!(wrong, good);
            assert_eq!(Journal::read(wrong.as_bytes()), Left::Unknown, "{wrong}");
        }
        assert_eq!(Journal::read(&[good.as_bytes(), b"\xff\n"].concat()), Left::Unknown);
    }

    #[test]
    fn only_notes_with_the_own_key_count() {
        use crate::files::key::tests::KEY;
        let good = text_with(State::Back);
        let own = KEY.get();
        for key in [Some(Key::of_a_test(7)), None] {
            KEY.set(key);
            let foreign = text_with(State::Back);
            assert!(matches!(Journal::read(good.as_bytes()), Left::Foreign(_)));
            KEY.set(own);
            assert!(matches!(Journal::read(foreign.as_bytes()), Left::Foreign(_)));
        }
        assert!(matches!(Journal::read(good.as_bytes()), Left::Run(_)));
        let other = good.replace("\tb.yml", "\tc.yml");
        assert!(other != good && matches!(Journal::read(other.as_bytes()), Left::Foreign(_)));
    }

    #[test]
    fn a_fingerprint_is_the_known_one() {
        assert_eq!(Fingerprint::of(b"").to_string(), "0:cbf29ce484222325");
        assert_eq!(Fingerprint::of(b"foobar").to_string(), "6:85944171f73967e8");
        assert_eq!(
            Fingerprint::read("6:85944171f73967e8"),
            Some(Fingerprint::of(b"foobar"))
        );
        assert_ne!(Fingerprint::of(b"a: 1"), Fingerprint::of(b"a: 2"));
        for wrong in ["", "6", "x:1", "1:x", "-"] {
            assert_eq!(Fingerprint::read(wrong), None, "{wrong}");
        }
    }
}
