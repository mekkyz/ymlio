//! The same call a second time: what it asks for can be there already.

use super::changes::{Changing, Request, Work};
use super::image_tag::Fit;
use super::one_file::Count;
use crate::conditions::text_of;
use crate::failure::Failure;
use crate::output::say_note;
use crate::places::{Wanted, has_value};
use ymlio_core::suggest::closest;
use ymlio_core::{Address, Tree};

impl Request {
    /// The call that finds the same places after this one has run. `None` if this one finds them again itself.
    pub(super) fn again(&self) -> Option<Request> {
        let steps: Vec<Work> = self.steps.iter().map(|work| self.step_after(work)).collect();
        let is_same = |(old, new): (&Work, &Work)| old.wanted().address() == new.wanted().address();
        let conditions = self.choice.conditions().after(|condition| {
            let old = condition.value().filter(|_| !condition.is_without);
            let new = old.and_then(|old| self.value_after(&condition.address, old));
            (self.path_after(&condition.address), new)
        });
        let document = self.choice.document().and_then(|name| self.document_after(name));
        let has_same_steps = self.steps.iter().zip(&steps).all(is_same);
        if has_same_steps && conditions == *self.choice.conditions() && document.is_none() {
            return None;
        }
        Some(Request {
            steps,
            choice: self.choice.after(conditions, document),
            options: self.options,
            is_trial: self.is_trial,
            has_json: self.has_json,
        })
    }

    fn step_after(&self, work: &Work) -> Work {
        let mut new = work.clone();
        if let Wanted::Path { typed, address } = new.wanted_mut() {
            let after = self.path_after(address);
            if after != *address {
                (*typed, *address) = (after.to_string(), after);
            }
        }
        new
    }

    fn path_after(&self, path: &Address) -> Address {
        let after = |path: Address, work: &Work| match (work, work.wanted().address()) {
            (Work::Set { value, .. }, Some(changed)) => path.after_change(changed, value),
            (Work::Rename { name, .. }, Some(old)) => path.after_move(old, &old.with_last_key(name)),
            (Work::Move { to, .. }, Some(old)) => path.after_move(old, to),
            _ => path,
        };
        self.steps.iter().fold(path.clone(), after)
    }

    /// The value that this call gives to a path with this value. `None` if it is another one or stays.
    fn value_after(&self, path: &Address, old: &str) -> Option<String> {
        let mut changed = self
            .steps
            .iter()
            .rev()
            .filter(|work| work.wanted().address() == Some(path));
        match changed.next()? {
            Work::Set { value, .. } => Some(value.clone()),
            Work::Tag { tag, .. } => match tag.fit(old) {
                Fit::Yes { image, .. } => Some(image),
                _ => None,
            },
            _ => None,
        }
    }

    /// The new name for `--document` if the call changes the kind or the name.
    fn document_after(&self, name: &str) -> Option<String> {
        let (kind, own) = name.split_once('/').filter(|(_, own)| !own.contains('/'))?;
        let new = |path: &str, old: &str| {
            let address = path.parse::<Address>().ok()?;
            self.value_after(&address, old).filter(|new| new != old)
        };
        match (new("kind", kind), new("metadata.name", own)) {
            (None, None) => None,
            (kind_after, own_after) => Some(format!(
                "{}/{}",
                kind_after.as_deref().unwrap_or(kind),
                own_after.as_deref().unwrap_or(own)
            )),
        }
    }

    /// True if a tip corrects a word of this call, and not only to what it is after the call.
    pub(super) fn has_typing_mistake(&self, again: &Request, failure: &Failure) -> bool {
        let is_move = self.steps.iter().any(|work| matches!(work, Work::Move { .. }));
        // the new path is a word of its own there
        let least = if is_move { 2 } else { 1 };
        let conditions = again.choice.conditions().iter().zip(self.choice.conditions().iter());
        let conditions = conditions
            .filter(|(new, old)| new != old)
            .map(|(new, _)| new.typed.clone());
        let steps = again.steps.iter().filter_map(|work| work.wanted().address());
        let new: Vec<String> = conditions.chain(steps.map(ToString::to_string)).collect();
        let is_new = |tip: &&String| new.iter().any(|new| tip.matches(new.as_str()).count() >= least);
        let mut tips = failure.messages.iter().flat_map(|message| &message.tips);
        tips.any(|tip| tip.starts_with("did you mean") && !is_new(&tip))
    }

    /// True for a path such as `users[name=wbe].name` if the list has an item `web`.
    pub(super) fn misspells_item(&self, tree: &Tree) -> bool {
        let is_misspelled = |work: &Work| {
            let (Work::Set { value, .. }, Some(address)) = (work, work.wanted().address()) else {
                return false;
            };
            let Some((all, old)) = address.all_items_of_change().filter(|(all, _)| all.has_open_values()) else {
                return false;
            };
            let places = (0..tree.documents().len()).filter_map(|number| tree.matches(number, &all).ok());
            let values = places.flatten().filter_map(|place| text_of(tree, place.found?.value));
            // web-1 is no mistake for web-2
            let letters = |text: &str| text.replace(|letter: char| letter.is_ascii_digit(), "");
            let is_other = |one: &String| one != value && letters(one) != letters(&old);
            let values: Vec<String> = values.filter(is_other).collect();
            closest(&old, values.iter().map(String::as_str)).is_some()
        };
        self.steps.iter().any(is_misspelled)
    }
}

/// What to say in place of the error.
pub(super) fn say_done(place: &str) {
    say_note(format!(
        "{place}: this is done already, most likely by the same command"
    ));
}

impl Changing<'_> {
    /// True if this call finds nothing any more because everything is there already.
    pub(super) fn is_done(&self, again: &Request) -> bool {
        let mut count = Count::new(again);
        let after = Changing {
            request: again,
            ..*self
        };
        let is_there = matches!(after.prepare(&mut count), Ok(None)) && count.has_everything(again);
        if !is_there || self.has_old_entry(again) {
            return false;
        }
        let mut count = Count::new(self.request);
        let failure = match self.prepare(&mut count) {
            Ok(Some(_)) => return false,
            Ok(None) => count.why_nothing(self.call, self.request, (self.source.shown_name(), None)),
            Err(failure) => Some(failure),
        };
        let is_mistake = |failure: Failure| self.request.has_typing_mistake(again, &failure);
        failure.is_some_and(|failure| !is_mistake(failure)) && !self.request.misspells_item(self.tree)
    }

    /// True if an entry to rename or to move is still there, so another one has its new path.
    fn has_old_entry(&self, again: &Request) -> bool {
        let is_moved = |work: &&Work| matches!(work, Work::Rename { .. } | Work::Move { .. });
        let old = self.request.steps.iter().filter(is_moved);
        old.filter_map(|work| work.wanted().address()).any(|address| {
            let documents = again.choice.documents(self.tree, address).unwrap_or_default();
            let mut documents = documents.into_iter();
            documents.any(|number| has_value(self.tree, number, address).unwrap_or(true))
        })
    }
}
