//! What is followed back through one file.

use crate::history::names::{Names, PathId};
use crate::history::numbering::Numbering;
use crate::history::snapshot::{Compared, Difference, Shape, Snapshot};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(super) enum Choice {
    /// Everything, also what is gone today.
    AllBut(HashSet<PathId>),
    /// Only these, each with its paths of today: two parts of today can come from the same old part.
    Only(HashMap<PathId, Vec<PathId>>),
}

pub(super) fn add_todays(paths: &mut HashMap<PathId, Vec<PathId>>, path: PathId, todays: Vec<PathId>) {
    let known = paths.entry(path).or_default();
    for today in todays {
        if !known.contains(&today) {
            known.push(today);
        }
    }
}

/// Something that is followed back through one file.
#[derive(Clone, Debug)]
pub(super) struct Strand {
    pub(super) prefix: PathId,
    pub(super) choice: Choice,
    /// Parts around chosen values that can be missing.
    pub(super) around_lost: HashSet<PathId>,
    /// Chosen places that count together with everything below them, as an alias does.
    pub(super) wholes: HashSet<PathId>,
    /// Only new names are wanted, because the value itself came from another side of a merge.
    pub(super) is_name_only: bool,
}

impl Strand {
    pub(super) fn all_below(prefix: PathId) -> Strand {
        Strand {
            prefix,
            choice: Choice::AllBut(HashSet::new()),
            around_lost: HashSet::new(),
            wholes: HashSet::new(),
            is_name_only: false,
        }
    }

    pub(super) fn concerning<'all>(&self, compared: &Compared<'all>, names: &Names) -> Vec<Difference<'all>> {
        let differences = compared.differences.iter();
        let concerning =
            differences.filter(|difference| !self.is_whole(difference.path) && self.concerns(difference, names));
        let mut found: Vec<_> = concerning.copied().collect();
        if self.wholes.is_empty() {
            return found;
        }
        let mut told = HashSet::new();
        for difference in &compared.differences {
            let entry = difference.new.or(difference.old);
            if entry.is_some_and(|entry| entry.content.shape == Shape::Comment) {
                continue;
            }
            let around = names.upwards(difference.path).filter(|path| self.is_whole(*path));
            for path in around.collect::<Vec<_>>() {
                if told.insert(path) {
                    let [old, new] =
                        [compared.old, compared.new].map(|version| version.and_then(|version| version.get(path)));
                    found.push(Difference { path, old, new });
                }
            }
        }
        found
    }

    pub(super) fn is_whole(&self, path: PathId) -> bool {
        self.wholes.contains(&path) && matches!(&self.choice, Choice::Only(paths) if paths.contains_key(&path))
    }

    pub(super) fn concerns(&self, difference: &Difference, names: &Names) -> bool {
        let path = difference.path;
        let is_chosen = match &self.choice {
            Choice::AllBut(except) => names.contains(self.prefix, path) && !except.contains(&path),
            Choice::Only(paths) => paths.contains_key(&path),
        };
        if !is_chosen || self.is_name_only && difference.old.is_some() && difference.new.is_some() {
            return false;
        }
        // in the overview each value is listed at its own place
        let is_listed = !self.todays(path).is_empty();
        // the place where an aliased value is written has the same change already
        let is_told =
            |origin: Option<PathId>| !is_listed && origin.is_some_and(|origin| names.contains(self.prefix, origin));
        match (difference.old, difference.new) {
            // the entries have this change, only the overview has nothing else for an empty list
            (Some(old), Some(new)) if old.is_only_filled(new) => is_listed,
            (Some(old), Some(new)) if old.is_other_behind(new) => is_listed || path == self.prefix,
            (Some(old), Some(new)) => !(old.origin == new.origin && is_told(old.origin)),
            (Some(entry), None) | (None, Some(entry)) => !(entry.is_merged && is_told(entry.origin)),
            (None, None) => false,
        }
    }

    pub(super) fn without(mut self, paths: &HashSet<PathId>) -> Strand {
        match &mut self.choice {
            Choice::AllBut(except) => except.extend(paths),
            Choice::Only(chosen) => chosen.retain(|path, _| !paths.contains(path)),
        }
        self
    }

    pub(super) fn only(&self, paths: impl Iterator<Item = PathId>, names: &Names) -> Strand {
        let chosen: HashMap<_, _> = paths.map(|path| (path, self.todays(path).to_vec())).collect();
        let mut around_lost = self.around_lost.clone();
        for path in chosen.keys() {
            around_lost.extend(names.upwards(*path).skip(1));
        }
        Strand {
            choice: Choice::Only(chosen),
            around_lost,
            ..self.clone_empty()
        }
    }

    pub(super) fn with_older_numbers(self, numbering: &Numbering, names: &mut Names) -> Strand {
        if numbering.is_empty() {
            return self;
        }
        let mut older = |path| numbering.older(path, names);
        Strand {
            prefix: older(self.prefix),
            choice: match self.choice {
                Choice::AllBut(except) => Choice::AllBut(except.into_iter().map(&mut older).collect()),
                Choice::Only(paths) => {
                    let mut found = HashMap::new();
                    for (path, todays) in paths {
                        add_todays(&mut found, older(path), todays);
                    }
                    Choice::Only(found)
                }
            },
            around_lost: self.around_lost.into_iter().map(&mut older).collect(),
            wholes: self.wholes.into_iter().map(&mut older).collect(),
            is_name_only: self.is_name_only,
        }
    }

    pub(super) fn clone_empty(&self) -> Strand {
        Strand {
            prefix: self.prefix,
            choice: Choice::Only(HashMap::new()),
            around_lost: HashSet::new(),
            wholes: self.wholes.clone(),
            is_name_only: self.is_name_only,
        }
    }

    pub(super) fn todays(&self, path: PathId) -> &[PathId] {
        match &self.choice {
            Choice::AllBut(_) => &[],
            Choice::Only(paths) => paths.get(&path).map_or(&[], Vec::as_slice),
        }
    }

    /// Such a part may have had another name, and then the value was lost on the way from there.
    pub(super) fn parts_around_lost(
        &self,
        new: Option<&Snapshot>,
        differences: &[Difference],
        names: &Names,
    ) -> Vec<PathId> {
        let Some(new) = new.filter(|_| !self.is_name_only) else {
            return Vec::new();
        };
        let fresh = differences.iter().filter(|one| one.old.is_none());
        let fresh = fresh.map(|one| one.path);
        match &self.choice {
            Choice::AllBut(_) if new.has(self.prefix) => Vec::new(),
            Choice::AllBut(_) => fresh.filter(|path| names.contains(*path, self.prefix)).collect(),
            Choice::Only(paths) => {
                let mut parts: Vec<_> = fresh.filter(|path| self.around_lost.contains(path)).collect();
                if !parts.is_empty() {
                    let lost = paths.keys().filter(|path| !new.has(**path));
                    let around: HashSet<_> = lost.flat_map(|path| names.upwards(*path)).collect();
                    parts.retain(|part| around.contains(part));
                }
                parts
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        matches!(&self.choice, Choice::Only(paths) if paths.is_empty())
    }

    /// Returns what does not fit into this strand.
    pub(super) fn join(&mut self, other: Strand, names: &Names) -> Option<Strand> {
        let is_alike = matches!(
            (&self.choice, &other.choice),
            (Choice::AllBut(_), Choice::AllBut(_)) | (Choice::Only(_), Choice::Only(_))
        );
        if is_alike && self.prefix != other.prefix || self.is_name_only != other.is_name_only {
            return Some(other);
        }
        self.around_lost.extend(&other.around_lost);
        self.wholes.extend(&other.wholes);
        match (&mut self.choice, other.choice) {
            (Choice::AllBut(one), Choice::AllBut(two)) => one.retain(|path| two.contains(path)),
            (Choice::Only(one), Choice::Only(two)) => {
                for (path, todays) in two {
                    add_todays(one, path, todays);
                }
            }
            (Choice::AllBut(except), Choice::Only(mut paths)) => {
                paths.retain(|path, _| !except.remove(path) && !names.contains(self.prefix, *path));
                let rest = Strand {
                    choice: Choice::Only(paths),
                    ..other
                };
                return (!rest.is_empty()).then_some(rest);
            }
            (Choice::Only(_), choice @ Choice::AllBut(_)) => {
                let only = std::mem::replace(&mut self.choice, choice);
                let prefix = std::mem::replace(&mut self.prefix, other.prefix);
                let only = Strand {
                    choice: only,
                    prefix,
                    ..other
                };
                return self.join(only, names);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::names::{Step, WHOLE_FILE};

    #[test]
    fn two_strands_at_one_commit_become_one() {
        let mut names = Names::new();
        let mut path = |name: &str| {
            let text = names.add_text(name);
            names.add(WHOLE_FILE, Step::Key(text))
        };
        let [a, b, c] = ["a", "b", "c"].map(&mut path);
        let strand = |choice| Strand {
            choice,
            ..Strand::all_below(WHOLE_FILE)
        };
        let all_but = |paths: &[PathId]| strand(Choice::AllBut(paths.iter().copied().collect()));
        let only = |paths: &[PathId]| strand(Choice::Only(paths.iter().map(|path| (*path, vec![*path])).collect()));
        let misses = |strand: &Strand| match &strand.choice {
            Choice::AllBut(except) => except.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            Choice::Only(_) => panic!("it follows everything"),
        };
        // what one of them leaves out is followed by the other one
        for (mut one, two, expected) in [
            (all_but(&[a, b]), all_but(&[b, c]), vec![b]),
            (all_but(&[a, b]), only(&[a]), vec![b]),
            (only(&[a]), all_but(&[a, b]), vec![b]),
            (all_but(&[a]), only(&[b]), vec![a]),
        ] {
            assert!(one.join(two, &names).is_none());
            assert_eq!(misses(&one), expected.into_iter().collect());
        }
        let mut one = only(&[a]);
        assert!(one.join(only(&[b]), &names).is_none());
        assert_eq!([one.todays(a), one.todays(b), one.todays(c)], [&[a][..], &[b], &[]]);
        let names_only = Strand {
            is_name_only: true,
            ..only(&[c])
        };
        assert!(
            one.join(names_only, &names).is_some(),
            "new names are followed on their own"
        );
    }
}
