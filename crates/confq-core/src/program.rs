//! The name of the program in messages, because people copy the commands in them.

use std::fmt::{Display, Formatter, Result};

/// The name of the command that was typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Program;

/// For a text such as `format!("{PROGRAM} get")`.
pub const PROGRAM: Program = Program;

impl Program {
    /// Such as `confq`.
    pub fn name(self) -> &'static str {
        "confq"
    }
}

impl Display for Program {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str(self.name())
    }
}
