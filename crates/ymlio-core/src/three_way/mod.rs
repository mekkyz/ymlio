//! Brings two changed versions of a file together, by the entries and not by the lines.

use crate::problem::{Problem, Result};
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Side};

/// Proves that `result` is `base` with exactly the changes of both sides, each one at its place.
pub fn prove(base: &str, ours: &str, theirs: &str, result: &str) -> Result<Vec<Change>> {
    witness::prove(base, ours, theirs, result).map_err(|Doubt(reason)| refuse(reason))
}

fn refuse(reason: impl Into<String>) -> Problem {
    Problem::new("not-merged", reason, "")
}
