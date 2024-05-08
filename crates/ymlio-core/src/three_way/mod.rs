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
use crate::problem::Result;
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Side};
use edits::{join, refuse};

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
    check_length(&[base, ours, theirs])?;
    let [text, swapped] = join(base, ours, theirs)?;
    let changes = prove(base, ours, theirs, &text)?;
    // the answer may not depend on which side is called ours
    if swapped != text {
        prove(base, theirs, ours, &swapped)?;
    }
    Ok(Merged { text, changes })
}

/// Proves that `result` is `base` with exactly the changes of both sides, each one at its place.
pub fn prove(base: &str, ours: &str, theirs: &str, result: &str) -> Result<Vec<Change>> {
    witness::prove(base, ours, theirs, result).map_err(|Doubt(reason)| refuse(reason))
}

/// Looks for data that neither side wrote in a text that git joined from their lines. An error means that nobody can say.
pub fn find_mistake(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<String>> {
    let texts = [base, ours, theirs];
    check_length(&texts)?;
    let is_template = |text: &&str| has_marks(text) && parse(text).is_template();
    if texts.iter().any(is_template) {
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
