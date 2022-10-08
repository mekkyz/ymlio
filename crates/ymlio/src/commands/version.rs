//! `ymlio version`.

use super::{Entry, Group};
use crate::command_line::Call;
use crate::failure::{Answer, Result};
use crate::output::print_bytes;

pub(super) const ENTRY: Entry = Entry {
    name: "version",
    group: Some(Group::More),
    line: "the version of this program",
    summary: "Print the version of this program",
    text: "'ymlio --version' does the same.",
    usage: "",
    examples: "  ymlio version",
    define: |command| command,
    run,
};

fn run(_call: &Call) -> Result<Answer> {
    print_bytes(format!("ymlio version {}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
    Ok(Answer::Fine)
}
