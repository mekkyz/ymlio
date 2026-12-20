//! The commits that count in the history of a file. Git can list them in several ways, but each one hides something: the
//! usual one a change that a merge threw away, `--simplify-merges` the main line if a branch did something and took it back.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// A commit with the commits before it.
pub(super) type Listed<Id> = (Id, Vec<Id>);

/// Leaves out merges that only bring two lines together. `listed` are the commits that changed the file and all merges, each
/// one before its parents. `contents` has the file of each one, if it is there. `lead` chooses one of several sides that
/// all have the file of the merge.
pub(super) fn simplify<Id: Copy + Eq + Hash>(
    listed: &[Listed<Id>],
    contents: &HashMap<Id, String>,
    mut lead: impl FnMut(Id, &[Id]) -> Option<Id>,
) -> Vec<Listed<Id>> {
    let ranks: HashMap<Id, usize> = listed.iter().enumerate().map(|(rank, (id, _))| (*id, rank)).collect();
    // what stands for a commit: the commit itself, or the next one before it that counts
    let mut stands_for: HashMap<Id, Option<Id>> = HashMap::new();
    let mut kept: HashMap<Id, Vec<Id>> = HashMap::new();
    for (id, parents) in listed.iter().rev() {
        let mut before: Vec<Id> = Vec::new();
        for parent in parents {
            let parent = stands_for.get(parent).copied().unwrap_or(Some(*parent));
            before.extend(parent.filter(|parent| !before.contains(parent)));
        }
        let is_same = |other: &Id| contents.get(other) == contents.get(id);
        if before.len() > 1 && before.iter().all(is_same) {
            let lead = lead(*id, &before).or(before.first().copied());
            before.retain(|side| Some(*side) == lead);
        }
        if before.len() > 1 {
            let sides = before.clone();
            let is_old = |side: &Id| {
                let mut others = sides.iter().filter(|other| *other != side);
                others.any(|other| is_before(*side, *other, &kept, &ranks))
            };
            let is_only_same = |side: &Id| is_same(side) && sides.iter().filter(|side| is_same(side)).count() == 1;
            before.retain(|side| !is_old(side) || is_only_same(side));
        }
        let only = match before.as_slice() {
            [] if !contents.contains_key(id) => Some(None),
            [only] if is_same(only) => Some(Some(*only)),
            _ => None,
        };
        stands_for.insert(*id, only.unwrap_or(Some(*id)));
        if only.is_none() {
            kept.insert(*id, before);
        }
    }
    let first = listed.first().and_then(|(id, _)| stands_for.get(id).copied().flatten());
    let mut reached = HashSet::new();
    let mut open: Vec<Id> = first.into_iter().collect();
    while let Some(id) = open.pop() {
        if reached.insert(id) {
            open.extend(kept.get(&id).into_iter().flatten());
        }
    }
    let ids = listed.iter().map(|(id, _)| *id).filter(|id| reached.contains(id));
    ids.filter_map(|id| Some((id, kept.remove(&id)?))).collect()
}

/// True if the first commit is in the history of the second one.
fn is_before<Id: Copy + Eq + Hash>(
    one: Id,
    two: Id,
    parents: &HashMap<Id, Vec<Id>>,
    ranks: &HashMap<Id, usize>,
) -> bool {
    let mut seen = HashSet::new();
    let mut open = vec![two];
    while let Some(next) = open.pop() {
        if next == one {
            return true;
        }
        // everything in the history of a commit is listed behind it
        if ranks.get(&next) < ranks.get(&one) && seen.insert(next) {
            open.extend(parents.get(&next).into_iter().flatten());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each commit is `ID PARENTS CONTENT`, the newest one first. The first side of a merge leads.
    fn simplified(text: &str) -> String {
        let letters = |word: &str| word.chars().filter(|letter| *letter != '-').collect::<Vec<_>>();
        let words: Vec<Vec<&str>> = text.split(", ").map(|commit| commit.split(' ').collect()).collect();
        let listed: Vec<_> = words
            .iter()
            .map(|words| (letters(words[0])[0], letters(words[1])))
            .collect();
        let there = words.iter().filter(|words| words[2] != "-");
        let contents = there
            .map(|words| (letters(words[0])[0], words[2].to_string()))
            .collect();
        let found = simplify(&listed, &contents, |_, sides| sides.first().copied());
        let shown = found
            .iter()
            .map(|(id, parents)| format!("{id}{}", parents.iter().collect::<String>()));
        shown.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn merges_stay_if_both_sides_count() {
        for (commits, expected, why) in [
            ("c b 3, b a 2, a - 1", "cb ba a", "no merge"),
            ("m bc 4, b a 2, c a 3, a - 1", "mbc ba ca a", "both changed the file"),
            ("m bc 2, b a 2, c a 3, a - 1", "mbc ba ca a", "a change was thrown away"),
            ("m ab 2, b a 2, a - 1", "ba a", "the first side did nothing"),
            ("m ab 1, b a 2, a - 1", "mab ba a", "the merge has the old file"),
            ("m ab 3, b a 2, a - 1", "mb ba a", "the merge has a file of its own"),
            ("m ac 1, c b 1, b a 2, a - 1", "a", "a branch took its change back"),
            ("m aa 1, a - 1", "a", "nobody changed it"),
            ("m aa 2, a - 1", "ma a", "only the merge changed it"),
            ("m -- 1", "m", "the file came with the merge"),
            ("m -- -", "", "there never was a file"),
            ("m ac -, c b -, b a 2, a - 1", "cb ba a", "a branch deleted it"),
        ] {
            assert_eq!(simplified(commits), expected, "{why}");
        }
    }
}
