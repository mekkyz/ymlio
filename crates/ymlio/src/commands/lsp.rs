//! `ymlio lsp`: the findings of `ymlio lint` in an editor, while somebody types.

use super::findings::{ignore, ignored};
use super::{Entry, Group, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::server;
use clap::Command;
use std::io::IsTerminal as _;

pub(super) const ENTRY: Entry = Entry {
    name: "lsp",
    group: Some(Group::Find),
    line: "the findings of lint in your editor, while you type",
    summary: "Show the findings of lint in an editor, while you type",
    text: "
An editor starts this command and talks to it over standard input and output,
in the Language Server Protocol. The settings for your editor are on the
page https://ymlio.com/docs/editors.

The findings are the ones of 'ymlio lint', and a comment such as
'# ymlio: ignore boolean-word' counts here too. At a mistake the editor offers
the possible repairs, and at a word such as no the quotes, true or false, or a
comment that allows it. Nothing changes before you choose one, and only the
editor writes the file. If you ask your editor about a value, it shows what
'ymlio why' says. It can also rename a key, as 'ymlio rename' does.

The exit code is 0 after the editor has said goodbye, and 1 if it just stops.",
    usage: "[OPTIONS]",
    examples: "
  ymlio lsp
  ymlio lsp --ignore boolean-word,lost-zero",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(ignore())
        // many editors add it to every server
        .arg(switch("stdio", "Talk over standard input and output, as always").hide(true))
}

fn run(call: &Call) -> Result<Answer> {
    let ignored = ignored::<ymlio_core::lint::Rule>(call)?;
    if std::io::stdin().is_terminal() {
        let failure = Failure::wrong_use("ymlio lsp is started by an editor and not by hand");
        return Err(failure.tip("https://ymlio.com/docs/editors has the settings for your editor"));
    }
    Ok(server::serve(ignored))
}
