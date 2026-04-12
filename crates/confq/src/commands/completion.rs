//! `confq completion`: tab completion for a shell.

use super::{Entry, Group};
use crate::command_line::{Call, completion};
use crate::failure::{Answer, Result};
use clap::{Arg, Command};

pub(super) const ENTRY: Entry = Entry {
    name: "completion",
    group: Some(Group::More),
    line: "tab completion for your shell, also for the keys in a file",
    summary: "Print a script for tab completion in your shell",
    text: "
The tab key completes commands, flags, files, and the keys of the file on the
command line. SHELL is bash, zsh, fish, elvish or powershell.",
    usage: "SHELL",
    examples: "
  eval \"$(confq completion bash)\"
  confq completion zsh > \"${fpath[1]}/_confq\"
  confq completion fish > ~/.config/fish/completions/confq.fish",
    define,
    run,
};

fn define(command: Command) -> Command {
    command.arg(Arg::new("shell").value_name("SHELL").help("The name of your shell"))
}

fn run(call: &Call) -> Result<Answer> {
    completion::print_script(call, &call.needed("shell", "SHELL")?)
}
