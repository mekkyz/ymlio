//! Keys that none of the files has, and the ones that were probably meant.

use crate::command_line::Call;
use crate::conditions::Condition;
use crate::failure::Failure;
use ymlio_core::suggest::{address_without_typing_mistakes, closest_address};
use ymlio_core::{Address, Tree};

/// A path or a condition on the command line.
pub(crate) struct Spelling {
    typed: String,
    address: Address,
    /// What stands behind the address, such as `=nginx:1.27`.
    end: String,
    /// The entries of the path, for a condition that is not about them.
    entries: Option<Address>,
    is_there: bool,
    meant: Option<Address>,
    similar: Option<Address>,
    /// With another key in front of the first `[*]`.
    other_start: Option<Address>,
}

/// The path with the closest key in place of a wrong one in front of its first `[*]`.
pub(crate) fn with_other_start(tree: &Tree, path: &Address) -> Option<Address> {
    let (start, rest) = path.split_before_stars();
    closest_address(tree, &start).map(|start| start.join(&rest))
}

impl Spelling {
    pub(crate) fn of_path(typed: &str, address: &Address) -> Spelling {
        Spelling {
            typed: typed.to_string(),
            address: address.clone(),
            end: String::new(),
            entries: None,
            is_there: false,
            meant: None,
            similar: None,
            other_start: None,
        }
    }

    pub(crate) fn of_condition(condition: &Condition, path: &Address) -> Spelling {
        let has_entries = condition.address.count_stars() == 0 && path.count_stars() > 0;
        Spelling {
            end: condition.end(),
            entries: has_entries.then(|| path.split_at_star(path.count_stars()).0),
            ..Spelling::of_path(&condition.typed, &condition.address)
        }
    }

    pub(crate) fn look(&mut self, tree: &Tree) {
        self.is_there = self.is_there || leads_somewhere(tree, &self.address);
        if self.is_there || self.meant.is_some() {
            return;
        }
        let below_entries = self.entries.as_ref().map(|entries| entries.join(&self.address));
        self.meant = address_without_typing_mistakes(tree, &self.address)
            .or(below_entries.filter(|address| leads_somewhere(tree, address)));
        if self.similar.is_none() {
            self.similar = self.meant.clone().or_else(|| closest_address(tree, &self.address));
        }
        if self.other_start.is_none() {
            self.other_start = with_other_start(tree, &self.address);
        }
    }

    /// The failure if the key is most likely a mistake.
    pub(crate) fn mistake(&self, call: &Call) -> Option<Failure> {
        let meant = self.meant.as_ref().filter(|_| !self.is_there)?;
        let message = format!("nothing here has {}, but there is {meant}", self.address);
        Some(Failure::new(message).tip(self.tip(call, meant)))
    }

    /// The command with another path if this one starts with a key that is nowhere.
    pub(crate) fn advice(&self, call: &Call) -> String {
        let similar = self.similar.as_ref().or(self.other_start.as_ref());
        similar.map(|similar| self.tip(call, similar)).unwrap_or_default()
    }

    /// The closest path, if this one leads nowhere.
    pub(crate) fn similar(&self) -> Option<&Address> {
        self.similar.as_ref().filter(|_| !self.is_there)
    }

    fn tip(&self, call: &Call, right: &Address) -> String {
        let right = format!("{right}{}", self.end);
        // the same path can stand behind --without too
        if self.address.count_stars() > 0 {
            call.did_you_mean_everywhere(&self.typed, &right)
        } else {
            call.did_you_mean(&self.typed, &right)
        }
    }
}

fn leads_somewhere(tree: &Tree, address: &Address) -> bool {
    (0..tree.documents().len()).any(|number| match tree.matches(number, address) {
        Ok(places) => places.iter().any(|place| place.found.is_some()),
        // such as a key that appears twice
        Err(problem) => !problem.is_missing(),
    })
}
