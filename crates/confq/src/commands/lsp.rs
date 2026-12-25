//! `confq lsp`: the findings of `confq lint` and `confq validate` in an editor, while somebody types.

use super::findings::ignore;
use super::{Entry, Group, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::server;
use clap::Command;
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;
use confq_core::{Problem, lint, schema};
use std::io::IsTerminal as _;

pub(super) const ENTRY: Entry = Entry {
    name: "lsp",
    group: Some(Group::Find),
    line: "the findings of lint and validate in your editor, while you type",
    summary: "Show the findings of lint and validate in an editor, while you type",
    text: "
An editor starts this command and talks to it over standard input and output,
in the Language Server Protocol. The settings for your editor are on the
page https://confq.dev/docs/editors.

The findings are the ones of 'confq lint' and 'confq validate', and a comment
such as '# confq: ignore boolean-word' counts here too. confq never goes online,
and a schema that a file names is only read from the folder that is open.

At a mistake the editor offers the possible repairs, and at a word such as no the
quotes, true or false, or a comment that allows it. At a key such as replcias, it
offers the right one. Nothing changes before you choose one, and only the editor
writes the file. If you ask your editor about a value, it shows what 'confq why'
says. It can also rename a key, as 'confq rename' does.

In a file that 'confq validate' knows by itself, the editor also offers the keys
and values that fit at the cursor, and says what a key is for.

In a TOML file, it only shows the findings of 'confq lint' and renames keys.

The exit code is 0 after the editor has said goodbye, and 1 if it just stops.",
    usage: "[OPTIONS]",
    examples: "
  confq lsp
  confq lsp --ignore boolean-word,lost-zero",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(ignore())
        // many editors add it to every server
        .arg(switch("stdio", "Talk over standard input and output, as always").hide(true))
}

/// The rules behind `--ignore`, of lint and of validate.
fn ignored(call: &Call) -> Result<(Vec<lint::Rule>, Vec<schema::Rule>)> {
    let (mut of_lint, mut of_validate) = (Vec::new(), Vec::new());
    for name in call.values("ignore") {
        let name = name.trim();
        match (name.parse(), name.parse()) {
            (Ok(rule), _) => of_lint.push(rule),
            (_, Ok(rule)) => of_validate.push(rule),
            (Err::<_, Problem>(problem), Err::<_, Problem>(_)) => {
                let names = schema::Rule::ALL.map(schema::Rule::name);
                let message = format!("--ignore: {}, and of validate {}", problem.message, names.join(", "));
                let similar = closest(name, names).map(|name| format!("did you mean {name}"));
                return Err(Failure::wrong_use(message).tip(similar.unwrap_or(problem.hint)));
            }
        }
    }
    Ok((of_lint, of_validate))
}

fn run(call: &Call) -> Result<Answer> {
    let (of_lint, of_validate) = ignored(call)?;
    if std::io::stdin().is_terminal() {
        let failure = Failure::wrong_use(format!("{PROGRAM} lsp is started by an editor and not by hand"));
        return Err(failure.tip("https://confq.dev/docs/editors has the settings for your editor"));
    }
    Ok(server::serve(of_lint, of_validate))
}
