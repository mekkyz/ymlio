//! What a path with `[*]` or `[**]` means for `set` and `delete`.

use super::changes::{Changing, Request, Work};
use super::one_file::Count;
use super::questions::{entries, none_has, none_has_document};
use crate::command_line::{Call, example};
use crate::conditions::EmptyKeys;
use crate::failure::{Cause, Failure, Result};
use crate::input::shown_name;
use crate::places::Wanted;
use crate::spelling::Spelling;
use confq_core::{Address, Editor, Match, NodeId, Path, Tree};
use std::collections::{HashMap, HashSet};

/// What was seen at one path, in all files together.
#[derive(Default)]
pub(super) struct Seen {
    /// True if a file has the part in front of the first star.
    pub(super) has_start: bool,
    pub(super) has_target: bool,
    /// How many places only `--without` leaves out.
    pub(super) left_out: usize,
    /// How many entries fit, but do not have the value.
    pub(super) lacking: usize,
    /// How many entries the conditions were asked for.
    pub(super) entries: usize,
    /// How many documents fit the conditions with `--where`.
    pub(super) documents: usize,
}

#[derive(Default)]
pub(super) struct Targets {
    /// Also the ones that are added.
    pub(super) found: Vec<(usize, Path)>,
    /// Entries that do not have the value and stay as they are.
    pub(super) lacking: Vec<(usize, Path)>,
}

struct Target {
    document: usize,
    path: Path,
    /// The value, or the entry that gets it.
    node: Option<NodeId>,
    is_there: bool,
    /// True if the way there leads through an alias.
    is_shared: bool,
}

impl Changing<'_> {
    /// `now` is the text after the changes that were already made.
    pub(super) fn targets(
        &self,
        now: Option<&Tree>,
        work: &Work,
        editor: &Editor,
        seen: &mut Seen,
        empty: &mut EmptyKeys,
    ) -> Result<Targets> {
        let Wanted::Path { address, .. } = work.wanted() else {
            return Ok(Targets::default());
        };
        let tree = now.unwrap_or(self.tree);
        let choice = &self.request.choice;
        let explain = |problem| choice.explain(self.call, self.source, tree, work.wanted(), problem);
        let places = choice.places(tree, now.map(|_| self.tree), address).map_err(explain)?;
        if let Some(problem) = places.problem {
            if self.is_one_of_several {
                return Ok(Targets::default());
            }
            return Err(choice.explain_missing(self.call, self.source, tree, work.wanted(), problem));
        }
        let is_set = work.is_set();
        let adds = is_set && (!self.is_one_of_several || self.request.options.creates_path);
        let counts =
            |place: &Match| adds || place.found.is_some() || is_set && has_list_for_new_item(tree, address, place);
        seen.has_start = true;
        seen.entries += places.looked_at;
        seen.documents += places.documents;
        for (document, place) in places.left_out.iter().filter(|(_, place)| counts(place)) {
            seen.left_out += 1;
            let file = (self.source.shown_name(), tree);
            choice
                .conditions()
                .add_empty(empty, file, address, (*document, Some(place)));
        }
        let (targets, lacking): (Vec<_>, Vec<_>) = places.found.into_iter().partition(|(_, place)| counts(place));
        seen.has_target |= !targets.is_empty();
        seen.lacking += lacking.len();
        let targets: Vec<Target> = targets
            .into_iter()
            .map(|(document, place)| target(tree, address, document, place))
            .collect::<confq_core::Result<_>>()
            .map_err(|problem| self.with_only_existing(explain(problem), address))?;
        let targets = self.without_doubles(tree, targets, work, editor);
        Ok(Targets {
            found: without_nested(targets, work).map_err(|failure| failure.in_file(self.source.shown_name()))?,
            lacking: lacking
                .into_iter()
                .map(|(document, place)| (document, place.path))
                .collect(),
        })
    }

    /// A value can be reached several times through aliases, but it changes only once.
    fn without_doubles(&self, tree: &Tree, targets: Vec<Target>, work: &Work, editor: &Editor) -> Vec<Target> {
        // an entry that gets a new key is not the value that another path replaces
        let place = |target: &Target| (target.node, target.is_there);
        let mut own: HashMap<_, bool> = HashMap::new();
        for target in &targets {
            *own.entry(place(target)).or_default() |= !target.is_shared;
        }
        let mut known = HashSet::new();
        let is_needed = |target: &Target| {
            if !target.is_shared {
                return true;
            }
            let is_first = known.insert(place(target));
            own.get(&place(target)) != Some(&true) && is_first && !self.is_right(tree, target, work, editor)
        };
        targets.into_iter().filter(is_needed).collect()
    }

    /// True if a shared value is already the new one.
    fn is_right(&self, tree: &Tree, target: &Target, work: &Work, editor: &Editor) -> bool {
        let (Work::Set { value, .. }, Some(node), true) = (work, target.node, target.is_there) else {
            return false;
        };
        let (document, path) = tree.locate_value(node);
        let mut trial = editor.clone();
        trial.set(document, &path, value, self.request.options).is_ok() && trial.text() == editor.text()
    }

    /// Adds the call that leaves out the entries at which this one stops, if it works in this file.
    pub(super) fn with_only_existing(&self, failure: Failure, address: &Address) -> Failure {
        let other = address.only_existing();
        // [**] needs a key behind it
        if other == *address || other.to_string().parse::<Address>().is_err() {
            return failure;
        }
        let trial = self.request.with_other_path(address, &other);
        let changing = Changing {
            request: &trial,
            ..*self
        };
        let works =
            trial.check_conditions().is_ok() && matches!(changing.prepare(&mut Count::new(&trial)), Ok(Some(_)));
        if !works {
            return failure;
        }
        let typed = |work: &Work| match work.wanted() {
            Wanted::Path { typed, address: path } if path == address => Some(typed.clone()),
            _ => None,
        };
        let typed = self.request.steps.iter().find_map(typed).unwrap_or_default();
        let command = self.call.corrected_without("--create", &typed, &other.to_string());
        failure.tip(example(format!(
            "{command} changes only the ones that are there, however deep"
        )))
    }
}

pub(super) fn several_documents(count: usize, work: &Work) -> Failure {
    let Wanted::Path { typed, .. } = work.wanted() else {
        return Failure::default();
    };
    Failure::new(format!("{count} documents have {typed}"))
        .tip("choose some of them with --where, such as --where kind=Deployment")
        .tip("--all-documents changes all of them")
}

/// A new item has no value yet, so its list has to be there.
fn has_list_for_new_item(tree: &Tree, address: &Address, place: &Match) -> bool {
    let star = address.count_stars();
    let list = address.list_of_new_item().map(|list| list.split_at_star(star).1);
    list.zip(place.entry(star)).is_some_and(|(list, entry)| {
        let lists = tree.values_below(entry, &list);
        lists.is_ok_and(|lists| !lists.is_empty())
    })
}

fn target(tree: &Tree, address: &Address, document: usize, place: Match) -> confq_core::Result<Target> {
    if let Some(found) = place.found {
        return Ok(Target {
            document,
            path: place.path,
            node: Some(found.value),
            is_there: true,
            is_shared: found.alias.is_some(),
        });
    }
    let star = address.count_stars();
    let node = place.entry(star).map(|entry| tree.resolve(entry)).transpose()?;
    let (_, rest) = address.split_at_star(star);
    Ok(Target {
        document,
        path: tree.locate(document, &Address::from(place.path.clone()).join(&rest))?,
        node,
        is_there: false,
        is_shared: place.is_shared_entry(star),
    })
}

/// `[**].a` can find an `a` inside of another one. Only the outer one is deleted, and `set` cannot change both.
fn without_nested(targets: Vec<Target>, work: &Work) -> Result<Vec<(usize, Path)>> {
    let targets: Vec<(usize, Path)> = targets
        .into_iter()
        .map(|target| (target.document, target.path))
        .collect();
    let known: HashSet<&(usize, Path)> = targets.iter().collect();
    let around = |(document, path): &(usize, Path)| {
        let mut here = (*document, path.clone());
        while let Some((outer, _)) = here.1.split_last() {
            here = (*document, outer);
            if known.contains(&here) {
                return Some(here.1);
            }
        }
        None
    };
    let mut outer = Vec::new();
    for target in &targets {
        match (around(target), work) {
            // the outer one is no image
            (None, _) | (Some(_), Work::Tag { .. }) => outer.push(target.clone()),
            (Some(_), Work::Delete { .. }) => {}
            // only the characters of the keys change, and they do not overlap
            (Some(_), Work::Rename { .. } | Work::Sort { .. } | Work::Move { .. }) => outer.push(target.clone()),
            (Some(around), Work::Set { .. }) => {
                let message = format!("{} is inside of {around}, so both cannot be set", target.1);
                return Err(Failure::new(message).tip("name one of them"));
            }
        }
    }
    Ok(outer)
}

impl Seen {
    pub(super) fn add(&mut self, other: &Seen) {
        self.has_start |= other.has_start;
        self.has_target |= other.has_target;
        self.left_out += other.left_out;
        self.lacking += other.lacking;
        self.entries += other.entries;
        self.documents += other.documents;
    }

    /// Why nothing changes at a path with a star, `None` if that is fine.
    pub(super) fn failure(
        &self,
        call: &Call,
        request: &Request,
        work: &Work,
        (word, files): (&str, Option<usize>),
        spelling: &Spelling,
        (similar, has_other_value): (String, bool),
    ) -> Option<Failure> {
        let address = work.wanted().address()?;
        let conditions = request.choice.conditions();
        if work.can_add() && self.lacking > 0 && conditions.wants_missing(address) {
            return Some(
                Failure::new(needs_create(&entries(self.lacking), self.lacking, address)).tip(call.create_adds_it()),
            );
        }
        if self.has_target || self.left_out > 0 {
            return None;
        }
        let new = |message: String| {
            let failure = Failure::new(message).because(Cause::MISSING);
            match files {
                None => failure.in_file(shown_name(word)),
                Some(_) => failure,
            }
        };
        let nothing_has = |what: &Address| match files {
            None => new(format!("nothing here has {what}")),
            Some(files) => new(none_has(word, files, &what.to_string())),
        };
        if !self.has_start {
            let (start, _) = address.split_before_stars();
            return Some(nothing_has(&start).tip(spelling.advice(call)));
        }
        let of_documents = conditions.wanted_of_documents(address);
        if self.documents == 0 && !of_documents.is_empty() {
            let message = match files {
                None => format!("no document has {of_documents}"),
                Some(files) => none_has_document(word, files, &format!("with {of_documents}")),
            };
            return Some(new(message).has_other_value(has_other_value).tip(similar));
        }
        let is_for_existing = address.is_only_for_existing();
        let (entry, _) = address.split_at_star(address.count_stars());
        let entry = if is_for_existing { address } else { &entry };
        if self.entries == 0 && !is_for_existing {
            let around = address.before_last_star();
            let failure = match files {
                Some(_) => nothing_has(entry),
                None if around.is_empty() => new("the file has no entries".into()),
                None => new(format!("{around} has no entries")),
            };
            // then nothing lacks the key either
            return (!conditions.has_without()).then_some(failure);
        }
        let wanted = conditions.wanted();
        if self.lacking > 0 || self.entries == 0 {
            let failure = if self.lacking == 0 {
                nothing_has(address)
            } else {
                let with = if wanted.is_empty() { "" } else { " with " };
                let place = format!("{entry}{with}{wanted}");
                new(no_entry_has(self.lacking, &place, &address.to_string()))
            };
            let tip = if work.can_add() {
                call.create_adds_it()
            } else {
                String::new()
            };
            return Some(failure.tip(spelling.advice(call)).tip(tip));
        }
        let message = if conditions.wanted_of_entries(address).is_empty() {
            format!("no document with {of_documents} has {address}")
        } else {
            no_entry_has(self.entries, &entry.to_string(), &wanted)
        };
        Some(new(message).has_other_value(has_other_value).tip(similar))
    }
}

fn no_entry_has(count: usize, place: &str, what: &str) -> String {
    if count == 1 {
        format!("the only entry at {place} has no {what}")
    } else {
        format!("none of the {count} entries at {place} has {what}")
    }
}

/// Says that a key is not added in several files, where `what` is such as `2 entries`.
pub(super) fn needs_create(what: &str, count: usize, address: &Address) -> String {
    let verb = if count == 1 { "lacks" } else { "lack" };
    format!("{what} {verb} {address}, and only --create adds it in several files")
}
