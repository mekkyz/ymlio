//! `ymlio why`: how programs read a value, and where it comes from.

use super::{Entry, Group, language, path_word, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Result};
use crate::input::Source;
use crate::output::print_bytes;
use crate::places::{Choice, Named, Wanted};
use clap::Command;
use ymlio_core::why::why;

pub(super) const ENTRY: Entry = Entry {
    name: "why",
    group: Some(Group::Find),
    line: "how programs read a value, and where it comes from",
    summary: "Explain how programs read a value, and where it comes from",
    text: "
Some programs read no as false, and others as the text \"no\". This shows what
each kind of program makes of a value, and which anchor, alias or merge key (<<)
brings it to its place. For a value that comes through <<, it also says that
some programs do not find it, such as js-yaml 5. Nothing is changed.",
    usage: "FILE PATH [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio why compose.yml services.web.environment.DEBUG
  ymlio why compose.yml:4   # the value on line 4",
    define,
    run,
};

fn define(command: Command) -> Command {
    Choice::flag(command.arg(yaml_file()).arg(path_word()).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    let choice = Choice::of(call)?;
    let wanted = Wanted::of(call, &word, &named)?;
    let (_, answer) = Source::work_on(call, &named.file, |source| {
        let tree = source.tree()?;
        let (document, path) = choice.one(call, source, &tree, &wanted)?;
        let answer = why(&tree, document, &path);
        let answer = answer.map_err(|problem| choice.explain(call, source, &tree, &wanted, problem))?;
        Ok(answer.to_string())
    })?;
    print_bytes(answer.as_bytes())?;
    Ok(Answer::Fine)
}
