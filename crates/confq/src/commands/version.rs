//! `confq version`.

use super::{Entry, Group};
use crate::command_line::Call;
use crate::failure::{Answer, Result};
use crate::output::{print_bytes, say};
use confq_core::program::PROGRAM;
use std::env::consts::{ARCH, OS};

pub(super) const ENTRY: Entry = Entry {
    name: "version",
    group: Some(Group::More),
    line: "the version of this program",
    summary: "Print the version of this program",
    text: "
The system it was built for is printed as a message.
-V and --version do the same.",
    usage: "",
    examples: "  confq version",
    define: |command| command,
    run,
};

fn run(_call: &Call) -> Result<Answer> {
    print_bytes(format!("{PROGRAM} version {}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
    say(format!("built for {OS} on {ARCH}"));
    Ok(Answer::Fine)
}
