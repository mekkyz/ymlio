//! The same call a second time: what it asks for can be there already.

use super::changes::{Request, Work};
use crate::conditions::{Condition, Fit, text_of};
use crate::failure::{Failure, Result};
use crate::output::say_note;
use confq_core::{Address, Path, Tree};

/// What the files have when a call finds nothing to change.
pub(super) struct Again<'r> {
    request: &'r Request,
    /// The old and the new path of the entry to rename or to move.
    paths: Option<(&'r Address, Address)>,
    has_old: bool,
    has_new: bool,
    /// The path that `--where` compares and that has the new value.
    changed: Option<&'r Address>,
}

impl<'r> Again<'r> {
    pub(super) fn new(request: &'r Request) -> Again<'r> {
        let paths = match request.steps.as_slice() {
            [Work::Rename { wanted, name }] => wanted.address().map(|old| (old, old.with_last_key(name))),
            [Work::Move { wanted, to }] => wanted.address().map(|old| (old, to.clone())),
            _ => None,
        };
        Again {
            request,
            paths,
            has_old: false,
            has_new: false,
            changed: None,
        }
    }

    pub(super) fn look(&mut self, tree: &Tree) {
        let choice = &self.request.choice;
        let documents = match choice.document() {
            Some(wanted) => tree
                .choose_document(&Path::default(), Some(wanted))
                .into_iter()
                .collect(),
            None => (0..tree.documents().len()).collect::<Vec<_>>(),
        };
        let values = |number: usize, address: &Address| {
            let places = tree.matches(number, address).unwrap_or_default().into_iter();
            places.filter_map(|place| Some(place.found?.value)).collect::<Vec<_>>()
        };
        // a key that is there twice is there too
        let is_there = |number: usize, address: &Address| match tree.matches(number, address) {
            Ok(places) => places.iter().any(|place| place.found.is_some()),
            Err(problem) => !problem.is_missing(),
        };
        if let Some((old, new)) = &self.paths {
            let fitting = choice.conditions().documents(tree, old, Fit::Yes).unwrap_or_default();
            for number in documents.iter().filter(|number| fitting.contains(number)) {
                self.has_old |= is_there(*number, old);
                self.has_new |= !values(*number, new).is_empty();
            }
        }
        for work in &self.request.steps {
            let (Work::Set { value, .. }, Some(address)) = (work, work.wanted().address()) else {
                continue;
            };
            let compares = |condition: &Condition| !condition.is_without && condition.address == *address;
            let has_value = |number: &usize| {
                let mut texts = values(*number, address)
                    .into_iter()
                    .filter_map(|value| text_of(tree, value));
                texts.any(|text| text == *value)
            };
            if choice.conditions().iter().any(compares) && documents.iter().any(has_value) {
                self.changed = Some(address);
            }
        }
    }

    /// No failure if the entry has its new path and the old one is gone. The one of `set` says that the value is there.
    pub(super) fn explain(self, place: &str, mut failure: Failure) -> Result<()> {
        if let Some((old, new)) = self.paths.filter(|_| self.has_new && !self.has_old) {
            say_note(format!(
                "{place}: {new} is there already and {old} is not, so nothing changes"
            ));
            return Ok(());
        }
        if let (Some(address), Some(message)) = (self.changed, failure.messages.first_mut()) {
            message.text += &format!(", but {address} has the new value already");
        }
        Err(failure)
    }
}
