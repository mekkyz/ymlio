//! `confq mcp`: find, change and check values from an app with an agent that has no terminal.

use super::{Entry, Group, option, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::mcp;
use clap::{Command, ValueHint};
use confq_core::program::PROGRAM;
use std::io::IsTerminal as _;

pub(super) const ENTRY: Entry = Entry {
    name: "mcp",
    group: Some(Group::More),
    line: "for apps with an agent that has no terminal",
    summary: "Let an app with an AI agent find, change and check values in one folder",
    text: "
An app starts this command and talks to it over standard input and output, in the
Model Context Protocol. The settings for your app are on the page
https://confq.dev/docs/mcp. An agent with a terminal does not need it, because it
can run confq itself.

The agent only gets to the files in FOLDER, also through links. It can find,
check and compare values, and change them only with --write. It sees a value of a
.env file, or of another one that often has passwords, only if it asks for exactly
this value.

There is no network and no port, and the command ends with the app.",
    usage: "--folder FOLDER [OPTIONS]",
    examples: "
  confq mcp --folder .
  confq mcp --folder /home/ada/shop --write",
    define,
    run,
};

fn define(command: Command) -> Command {
    let folder = option("folder", "FOLDER", "The only folder that the agent can use");
    command
        .arg(folder.value_hint(ValueHint::DirPath))
        .arg(switch("write", "Let the agent change files too"))
}

fn run(call: &Call) -> Result<Answer> {
    let Some(folder) = call.value("folder") else {
        let failure = Failure::wrong_use("--folder is missing");
        return Err(failure.tip("--folder . is the current folder, and an app needs the whole path"));
    };
    let real = std::fs::canonicalize(&folder).ok().filter(|real| real.is_dir());
    let Some(real) = real else {
        return Err(Failure::new(format!("there is no folder {folder}")));
    };
    if std::io::stdin().is_terminal() {
        let failure = Failure::wrong_use(format!("{PROGRAM} mcp is started by an app and not by hand"));
        return Err(failure.tip("https://confq.dev/docs/mcp has the settings for your app"));
    }
    Ok(mcp::serve(real, call.has("write")))
}
