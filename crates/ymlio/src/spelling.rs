//! Keys that none of the files has, and the ones that were probably meant.

use crate::command_line::Call;
use crate::conditions::Condition;
use crate::failure::{Failure, Result};
use crate::files::read_content;
use crate::places::Named;
use ymlio_core::suggest::{
    address_without_slips, address_without_typing_mistakes, closest_address, from_other_tools, needs_language,
    with_forgotten_star,
};
use ymlio_core::{Address, Step, Tree};

/// A path or a condition on the command line.
pub(crate) struct Spelling {
    typed: String,
    address: Address,
    /// `None` for a path.
    condition: Option<Condition>,
    /// The `--without` of this condition has a value that no file has so far.
    is_idle: bool,
    /// The same `--without` with a value that is there.
    other_value: Option<String>,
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

/// Reads a path of the command line. `end` stands behind it in the same word, such as `=nginx:1.27`.
pub(crate) fn read_path(call: &Call, typed: &str, end: &str) -> Result<Address> {
    let problem = match typed.parse() {
        Ok(address) => return Ok(address),
        Err(problem) => problem,
    };
    // a mistake in a path is wrong use and no problem of the file
    let failure = Failure::wrong_use(problem.message);
    let tip = |right: &Address| call.did_you_mean(&format!("{typed}{end}"), &format!("{right}{end}"));
    let with_dot = with_quoted_dot(typed);
    // the whole file
    let other = from_other_tools(typed).or_else(|| (typed == ".").then(Address::default));
    let is_known = |address: &Option<Address>| is_in_named_file(call, address.as_ref()?);
    let is_dot_in_file = is_known(&with_dot);
    if is_dot_in_file == Some(true)
        && is_known(&other) != Some(true)
        && let Some(right) = &with_dot
    {
        return Err(failure.tip(tip(right)));
    }
    let Some(right) = other else {
        return Err(if needs_language(typed) {
            no_language()
        } else {
            failure.tip(problem.hint)
        });
    };
    let is_there = is_known(&Some(right.clone()));
    // a..b has one dot too many, unless there is a b below a
    let is_slip = right.count_stars() == 0 || typed.trim_start_matches('.').contains("..");
    if is_there == Some(false) && is_slip && !typed.starts_with('$') {
        return Err(failure.tip(problem.hint));
    }
    let program = if typed.starts_with('$') { "JSONPath" } else { "yq" };
    let failure = Failure::wrong_use(format!("the path {typed} is written as for {program}")).tip(tip(&right));
    // nobody has looked into the files of a folder yet
    Err(if is_there.is_none() && with_dot.is_some() {
        failure.tip(problem.hint)
    } else {
        failure
    })
}

/// A key such as `.hidden` needs quotes.
fn with_quoted_dot(typed: &str) -> Option<Address> {
    let name = typed.strip_prefix('.')?;
    let (name, rest) = name.split_at(name.find(['.', '[']).unwrap_or(name.len()));
    let key: Address = format!("\".{name}\"").parse().ok().filter(|_| !name.is_empty())?;
    let whole = format!("{key}{rest}");
    whole.parse().ok()
}

/// `None` if the command line does not name one file that can be read.
fn is_in_named_file(call: &Call, address: &Address) -> Option<bool> {
    let content = read_content(std::path::Path::new(&Named::read(&call.value("file")?).file)).ok()?;
    let tree = ymlio_core::parse(std::str::from_utf8(&content).ok()?);
    Some((0..tree.documents().len()).any(|number| has_entries(&tree, number, address)))
}

/// True if there is a value, or an entry that could have it.
pub(crate) fn has_entries(tree: &Tree, document: usize, address: &Address) -> bool {
    tree.matches(document, address).is_ok_and(|places| !places.is_empty())
}

/// The command with a path in place of one that was written for another program.
pub(crate) fn instead_of(call: &Call, typed: &str, right: &Address) -> String {
    let is_star = |step: &Step| step.as_key() == Some("*");
    let path: ymlio_core::Result<ymlio_core::Path> = typed.parse();
    if path.is_ok_and(|path| path.steps().iter().any(is_star)) {
        format!("every entry is [*]: {}", call.corrected(typed, &right.to_string()))
    } else {
        call.did_you_mean(typed, &right.to_string())
    }
}

pub(crate) fn no_language() -> Failure {
    Failure::wrong_use("ymlio has paths, but no language like the one of yq")
        .tip("https://github.com/mikefarah/yq can do this")
}

impl Spelling {
    pub(crate) fn of_path(typed: &str, address: &Address) -> Spelling {
        Spelling {
            typed: typed.to_string(),
            address: address.clone(),
            condition: None,
            is_idle: true,
            other_value: None,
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
            condition: Some(condition.clone()),
            ..Spelling::of_path(&condition.typed, &condition.address)
        }
    }

    pub(crate) fn look(&mut self, tree: &Tree) {
        if let Some(condition) = &self.condition {
            self.is_idle = self.is_idle && condition.is_idle(tree);
            if self.is_idle && self.other_value.is_none() {
                self.other_value = condition.similar(tree);
            }
        }
        self.is_there = self.is_there || leads_somewhere(tree, &self.address);
        if self.is_there || self.meant.is_some() {
            return;
        }
        let below_entries = self.entries.as_ref().map(|entries| entries.join(&self.address));
        let other = from_other_tools(&self.address.to_string());
        let without_mistakes = match self.condition {
            Some(_) => address_without_slips(tree, &self.address).or_else(|| with_forgotten_star(tree, &self.address)),
            None => address_without_typing_mistakes(tree, &self.address),
        };
        self.meant = without_mistakes.or_else(|| {
            let mut others = below_entries.into_iter().chain(other);
            others.find(|address| leads_somewhere(tree, address))
        });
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

    /// What to say about a `--without` that leaves out nothing because its value is nowhere, and what was probably meant.
    pub(crate) fn idle(&self, call: &Call) -> Option<(String, String)> {
        let condition = self.condition.as_ref().filter(|_| self.is_idle)?;
        let tip = |other: &String| call.did_you_mean_everywhere(&self.typed, other);
        let message = nothing_has(&condition.typed);
        Some((message, self.other_value.as_ref().map(tip).unwrap_or_default()))
    }

    /// The same for a key that is nowhere. This can be right, so it is no error.
    pub(crate) fn idle_key(&self) -> Option<String> {
        let condition = self.condition.as_ref().filter(|one| one.is_without && !self.is_there)?;
        Some(nothing_has(&condition.typed))
    }

    /// The command with another path if this one starts with a key that is nowhere.
    pub(crate) fn advice(&self, call: &Call) -> String {
        let similar = self.similar.as_ref().or(self.other_start.as_ref());
        if let Some(similar) = similar {
            return self.tip(call, similar);
        }
        let other = from_other_tools(&self.typed).filter(|right| right.count_stars() > 0);
        other
            .map(|right| instead_of(call, &self.typed, &right))
            .unwrap_or_default()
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

fn nothing_has(typed: &str) -> String {
    format!("nothing here has {typed}, so --without leaves out nothing")
}

fn leads_somewhere(tree: &Tree, address: &Address) -> bool {
    (0..tree.documents().len()).any(|number| match tree.matches(number, address) {
        Ok(places) => places.iter().any(|place| place.found.is_some()),
        // such as a key that appears twice
        Err(problem) => !problem.is_missing(),
    })
}
