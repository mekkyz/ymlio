//! Brings two changed versions of a file together, by the entries and not by the lines.
//!
//! ```
//! use ymlio_core::three_way::merge;
//!
//! let merged = merge("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n")?;
//! assert_eq!(merged.text, "a: 2\nb: 2\n");
//! assert!(merge("a: 1\n", "a: 2\n", "a: 3\n").is_err());
//! # Ok::<(), ymlio_core::Problem>(())
//! ```

mod edits;

use crate::parser::{parse, template::has_marks};
use crate::problem::{Problem, Result};
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Finding, Side};
use edits::{join, refuse};

/// How messages call the three versions.
const NAMES: [&str; 3] = ["the base", "ours", "theirs"];

/// Longer texts are left to git.
const LONGEST: usize = 5_000_000;

/// A proved merge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Merged {
    /// Every line of it comes from one of the two sides.
    pub text: String,
    /// What the two sides changed, in the order of the text.
    pub changes: Vec<Change>,
}

/// Merges by entries. It refuses, with a reason, whatever it cannot prove.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Result<Merged> {
    check_length([base, ours, theirs])?;
    let [text, swapped] = join(base, ours, theirs)?;
    // nobody has seen this text
    let explain = |problem: Problem| {
        if problem.message.contains("the result") {
            refuse("the changes of both sides do not fit together")
        } else {
            problem
        }
    };
    let changes = prove(base, ours, theirs, &text).map_err(explain)?;
    // the answer may not depend on which side is called ours
    if swapped != text {
        prove(base, theirs, ours, &swapped).map_err(explain)?;
    }
    Ok(Merged { text, changes })
}

/// Proves that `result` is `base` with exactly the changes of both sides, each one at its place.
pub fn prove(base: &str, ours: &str, theirs: &str, result: &str) -> Result<Vec<Change>> {
    witness::prove(base, ours, theirs, result).map_err(|Doubt(reason)| refuse(reason))
}

/// Looks at a text that git joined from the lines of both sides. An error means that not everything in it can be judged.
pub fn judge(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<Finding>> {
    let texts = [base, ours, theirs];
    check_length(texts)?;
    let is_template = |(text, _): &(&str, &str)| has_marks(text) && parse(text).is_template();
    if let Some((_, name)) = texts.into_iter().zip(NAMES).find(is_template) {
        return Err(refuse(format!("{name} is a template")));
    }
    witness::judge(base, ours, theirs, joined).map_err(|Doubt(reason)| refuse(reason))
}

fn check_length(texts: [&str; 3]) -> Result<()> {
    match texts.into_iter().zip(NAMES).find(|(text, _)| text.len() > LONGEST) {
        Some((_, name)) => Err(refuse(format!("{name} is longer than 5 MB"))),
        None => Ok(()),
    }
}
