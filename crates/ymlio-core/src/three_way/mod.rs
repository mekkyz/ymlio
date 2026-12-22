//! Brings two changed versions of a file together, by the entries and not by the lines.

use crate::parser::parse;
use crate::problem::{Problem, Result};
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Side};

/// Longer texts are left to git.
const LONGEST: usize = 5_000_000;

/// Proves that `result` is `base` with exactly the changes of both sides, each one at its place.
pub fn prove(base: &str, ours: &str, theirs: &str, result: &str) -> Result<Vec<Change>> {
    witness::prove(base, ours, theirs, result).map_err(|Doubt(reason)| refuse(reason))
}

/// Looks for data that neither side wrote in a text that git joined from their lines. An error means that nobody can say.
pub fn find_mistake(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<String>> {
    let texts = [base, ours, theirs];
    check_length(&texts)?;
    if texts.iter().any(|text| parse(text).is_template()) {
        return Err(refuse("it is a template"));
    }
    witness::find_mistake(base, ours, theirs, joined).map_err(|Doubt(reason)| refuse(reason))
}

fn check_length(texts: &[&str]) -> Result<()> {
    if texts.iter().any(|text| text.len() > LONGEST) {
        return Err(refuse("it is longer than 5 MB"));
    }
    Ok(())
}

fn refuse(reason: impl Into<String>) -> Problem {
    Problem::new("not-merged", reason, "")
}
