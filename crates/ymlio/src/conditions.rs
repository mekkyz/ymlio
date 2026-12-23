//! `--where` and `--without`: conditions for whole documents, or for the entries of a `[*]`.

use crate::command_line::{Call, shell_word};
use crate::failure::{Failure, Result};
use crate::places::wrong_path;
use clap::{Arg, ArgAction, Command};
use ymlio_core::suggest::closest;
use ymlio_core::{Address, Kind, Match, NodeId, Tree};

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Condition {
    pub(crate) typed: String,
    pub(crate) address: Address,
    /// `None` if any value counts.
    value: Option<String>,
    is_without: bool,
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Conditions(Vec<Condition>);

impl Conditions {
    pub(crate) fn flags(command: Command) -> Command {
        let flag = |name: &'static str, value: &'static str, help: &'static str| {
            Arg::new(name)
                .long(name)
                .value_name(value)
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .help(help)
        };
        command
            .arg(flag(
                "where",
                "PATH=VALUE",
                "Only where this value is, such as\nkind=Deployment. It can be given again",
            ))
            .arg(flag("without", "PATH[=VALUE]", "Only where this key or value is not"))
    }

    pub(crate) fn of(call: &Call) -> Result<Conditions> {
        let with = call.values("where").into_iter().map(|typed| (typed, false));
        let without = call.values("without").into_iter().map(|typed| (typed, true));
        let read = |(typed, is_without): (String, bool)| Condition::read(&typed, is_without);
        with.chain(without).map(read).collect::<Result<_>>().map(Conditions)
    }

    /// Only `--where`, for commands without the other flag.
    pub(crate) fn of_where(call: &Call) -> Result<Conditions> {
        let typed = call.values("where");
        let read = typed.iter().map(|typed| Condition::read(typed, false));
        read.collect::<Result<_>>().map(Conditions)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Condition> {
        self.0.iter()
    }

    /// Such as `kind=Deployment and no spec.replicas`.
    pub(crate) fn shown(&self) -> String {
        let show = |condition: &Condition| {
            let no = if condition.is_without { "no " } else { "" };
            format!("{no}{}", condition.typed)
        };
        self.0.iter().map(show).collect::<Vec<_>>().join(" and ")
    }

    /// Refuses conditions that could be read in two ways.
    pub(crate) fn check(&self, paths: &[&Address]) -> Result<()> {
        for condition in self.0.iter().filter(|condition| condition.address.count_stars() > 0) {
            let shares = |path: &&&Address| path.count_shared_stars(&condition.address) > 0;
            let Some(other) = paths.iter().find(|path| !shares(path)) else {
                continue;
            };
            if let Some(path) = paths.iter().find(shares) {
                let message = format!("{} fits the path {path}, but not {other}", condition.with_flag());
                return Err(Failure::wrong_use(message).tip(format!("change {other} in a call of its own")));
            }
            if let Some(path) = paths.iter().find(|path| path.count_stars() > 0) {
                let message = format!(
                    "{} and the path {path} do not start with the same [*]",
                    condition.with_flag()
                );
                return Err(Failure::wrong_use(message).tip(condition.at_entries_of(path)));
            }
        }
        Ok(())
    }

    /// The documents that are meant. Conditions about the entries of the path do not count here.
    pub(crate) fn documents(&self, tree: &Tree, path: &Address) -> ymlio_core::Result<Vec<usize>> {
        let mut found = Vec::new();
        for number in 0..tree.documents().len() {
            if self.fit_document(tree, number, path)? {
                found.push(number);
            }
        }
        Ok(found)
    }

    pub(crate) fn fit_document(&self, tree: &Tree, number: usize, path: &Address) -> ymlio_core::Result<bool> {
        let mut about_document = self
            .0
            .iter()
            .filter(|condition| path.count_shared_stars(&condition.address) == 0);
        about_document.try_fold(true, |fits, condition| {
            Ok(fits && condition.is_true(tree, &condition.values_in(tree, number)?))
        })
    }

    pub(crate) fn fit_entry(&self, tree: &Tree, path: &Address, place: &Match) -> ymlio_core::Result<bool> {
        for condition in &self.0 {
            let shared = path.count_shared_stars(&condition.address);
            if let Some(entry) = place.entry(shared) {
                let (_, rest) = condition.address.split_at_star(shared);
                if !condition.is_true(tree, &tree.values_below(entry, &rest)?) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// The whole command with another value for `--where`, if the file has one that is close to it.
    pub(crate) fn similar(&self, call: &Call, tree: &Tree) -> Option<String> {
        self.0
            .iter()
            .filter(|condition| !condition.is_without)
            .find_map(|condition| {
                let wanted = condition.value.as_deref()?;
                let ids = (0..tree.documents().len()).filter_map(|number| condition.values_in(tree, number).ok());
                let values: Vec<_> = ids.flatten().filter_map(|id| text_of(tree, id)).collect();
                let value = closest(wanted, values.iter().map(String::as_str)).filter(|value| *value != wanted)?;
                let path = condition.typed.strip_suffix(wanted)?;
                Some(call.did_you_mean(&condition.typed, &format!("{path}{value}")))
            })
    }
}

impl Condition {
    fn read(typed: &str, is_without: bool) -> Result<Condition> {
        // brackets of the path can hold an = of their own
        let end = typed.rfind(']').unwrap_or(0);
        let at = typed.get(end..).and_then(|rest| rest.find('=')).map(|at| end + at);
        let (path, value) = match at.and_then(|at| Some((typed.get(..at)?, typed.get(at + 1..)?))) {
            Some((path, value)) => (path, Some(value.to_string())),
            None => (typed, None),
        };
        if path.is_empty() || value.is_none() && !is_without {
            let (flag, what) = if is_without {
                ("--without", "a path such as spec.replicas")
            } else {
                ("--where", "a path and a value such as kind=Deployment")
            };
            return Err(Failure::wrong_use(format!("{flag} needs {what}, not \"{typed}\"")));
        }
        Ok(Condition {
            typed: typed.to_string(),
            address: path.parse().map_err(wrong_path)?,
            value,
            is_without,
        })
    }

    fn flag(&self) -> &'static str {
        if self.is_without { "--without" } else { "--where" }
    }

    fn with_flag(&self) -> String {
        format!("{} {}", self.flag(), self.typed)
    }

    /// Ready to paste into a shell.
    pub(crate) fn as_words(&self) -> String {
        format!("{} {}", self.flag(), shell_word(&self.typed))
    }

    /// `=VALUE` as it was typed.
    pub(crate) fn end(&self) -> String {
        self.value.as_ref().map(|value| format!("={value}")).unwrap_or_default()
    }

    /// The same condition for the entries of a path.
    fn at_entries_of(&self, path: &Address) -> String {
        let (_, key) = self.address.split_at_star(self.address.count_stars());
        let (entry, _) = path.split_at_star(path.count_stars());
        let address = entry.join(&key).to_string();
        // [**] needs its key
        if address.parse::<Address>().is_err() {
            return String::new();
        }
        format!("such as {} {}", self.flag(), shell_word(&(address + &self.end())))
    }

    fn values_in(&self, tree: &Tree, number: usize) -> ymlio_core::Result<Vec<NodeId>> {
        match tree.matches(number, &self.address) {
            Ok(places) => Ok(places.iter().filter_map(|place| Some(place.found?.value)).collect()),
            Err(problem) if problem.is_missing() => Ok(Vec::new()),
            Err(problem) => Err(problem),
        }
    }

    fn is_true(&self, tree: &Tree, values: &[NodeId]) -> bool {
        let is_there = match &self.value {
            Some(wanted) => values
                .iter()
                .any(|value| text_of(tree, *value).as_ref() == Some(wanted)),
            None => !values.is_empty(),
        };
        is_there != self.is_without
    }
}

/// `None` for a map or a list.
pub(crate) fn text_of(tree: &Tree, value: NodeId) -> Option<String> {
    let value = tree.resolve(value).ok()?;
    (tree.node(value).kind == Kind::Scalar).then(|| tree.value(value).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conditions(with: &[&str], without: &[&str]) -> Conditions {
        let read = |typed: &[&str], is_without| -> Vec<Condition> {
            typed
                .iter()
                .map(|typed| Condition::read(typed, is_without).unwrap())
                .collect()
        };
        Conditions([read(with, false), read(without, true)].concat())
    }

    #[test]
    fn conditions_are_split_behind_their_path() {
        for (typed, path, value) in [
            ("kind=Deployment", "kind", "Deployment"),
            ("a.b=c=d", "a.b", "c=d"),
            ("list[name=web].on=x", "list[name=web].on", "x"),
            ("a=", "a", ""),
            ("a[*].b=1", "a[*].b", "1"),
        ] {
            let condition = Condition::read(typed, false).unwrap();
            assert_eq!(
                (condition.address.to_string().as_str(), condition.value.as_deref()),
                (path, Some(value))
            );
        }
        for typed in ["kind", "=x", "", "list[name=web].on"] {
            assert!(Condition::read(typed, false).is_err(), "{typed}");
        }
        for (typed, value) in [("list[name=web].on", None), ("a=", Some("")), ("a", None)] {
            assert_eq!(Condition::read(typed, true).unwrap().value.as_deref(), value, "{typed}");
        }
        assert!(Condition::read("", true).is_err() && Condition::read("=x", true).is_err());
    }

    #[test]
    fn a_condition_with_a_star_needs_the_star_of_the_path() {
        for (paths, with, without, expected) in [
            (vec!["a[*].b"], vec!["a[*].c=1", "kind=x"], vec!["a[*].b"], None),
            (vec!["a.b"], vec!["a[*].c=1"], vec![], None),
            (vec!["a[*].b", "a[*].d"], vec![], vec!["a[*].b"], None),
            (
                vec!["a[*].b"],
                vec![],
                vec!["[**].c"],
                Some((
                    "--without [**].c and the path a[*].b do not start with the same [*]",
                    "--without 'a[*].c'",
                )),
            ),
            (
                vec!["[**].b"],
                vec!["a[*].c=1"],
                vec![],
                Some((
                    "--where a[*].c=1 and the path [**].b do not start with the same [*]",
                    "--where '[**].c=1'",
                )),
            ),
            (
                vec!["a[*].b", "version"],
                vec![],
                vec!["a[*].b"],
                Some((
                    "--without a[*].b fits the path a[*].b, but not version",
                    "change version in a call of its own",
                )),
            ),
        ] {
            let paths: Vec<Address> = paths.iter().map(|path| path.parse().unwrap()).collect();
            let found = conditions(&with, &without).check(&paths.iter().collect::<Vec<_>>());
            let Some((message, tip)) = expected else {
                assert_eq!(found, Ok(()));
                continue;
            };
            let failure = found.unwrap_err();
            assert!(failure.is_wrong_use);
            assert_eq!(failure.messages[0].text, message);
            assert!(
                failure.messages[0].tips[0].contains(tip),
                "{:?}",
                failure.messages[0].tips
            );
        }
    }
}
