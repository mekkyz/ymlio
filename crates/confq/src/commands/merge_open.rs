//! `confq merge FILE`: a file in the middle of a conflict. It names the places that need a side.

use super::merge::{answer, told};
use super::wants_json;
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::files::Options;
use crate::input::{STANDARD_INPUT, language_of, read, refuse_other_file};
use crate::merging::{
    Choices, Outcome, Reading, Solved, State, Version, merge_with_choices, shown_place, state_of, unmerged_versions,
};
use crate::output::{one_line, plural, print_bytes, print_text, say, say_tip};
use crate::writing::{past, write_named};
use confq_core::program::PROGRAM;
use confq_core::text::decode;
use confq_core::three_way::{Change, OpenPlace, Side};
use confq_core::{Json, Tree, json, parse_as};
use std::path::Path;

pub(super) fn choices(call: &Call) -> Result<Choices> {
    let mut choices = Choices::default();
    for (name, side) in [("take-ours", Side::Ours), ("take-theirs", Side::Theirs)] {
        for path in call.values(name) {
            choices.add(&path, side)?;
        }
    }
    Ok(choices)
}

pub(super) fn run_unmerged(call: &Call, file: &str) -> Result<Answer> {
    if file == STANDARD_INPUT {
        return Err(Failure::wrong_use("OURS is missing"));
    }
    refuse_other_file(file)?;
    let has_json = wants_json(call)?;
    let choices = choices(call)?;
    let is_trial = call.has("dry-run");
    let now = read(call, file)?;
    let versions = unmerged_versions(file)?;
    let state = state_of(&versions, &now)?;
    let ready = || say_tip(format!("look at it, then: git add {}", shell_word(file)));
    if state == State::Repaired && choices.is_empty() && !has_json {
        say(format!(
            "{}: no mark of a conflict is left in it",
            one_line(file, usize::MAX)
        ));
        ready();
        return Ok(Answer::Fine);
    }
    let solved = merge_with_choices(&versions, None, Reading::of(file), &choices)?;
    let output = call.value("output").filter(|output| output != STANDARD_INPUT);
    let is_done = solved.merged.outcome.is_fine();
    if let Some(output) = output.as_ref().filter(|output| Path::new(output).exists()) {
        return Err(
            Failure::new(format!("{output} exists, so it stays as it is")).tip("-o takes the name of a new file")
        );
    }
    if is_done && output.is_none() && !is_trial && state != State::AsGitLeftIt {
        let message = format!("{file} is not as git left it, so {PROGRAM} does not write over your changes");
        let tip = format!(
            "git checkout -m {} brings the conflict back, and -o takes a new file",
            shell_word(file)
        );
        return Err(Failure::new(message).tip(tip));
    }
    let merged = &solved.merged;
    say(format!(
        "{}: {}",
        one_line(file, usize::MAX),
        told_open(&solved, &choices)
    ));
    let is_written = is_done && !is_trial;
    if is_written {
        let before = output.is_none().then_some(now.as_slice());
        let options = Options {
            force: before.is_some(),
            ..Options::default()
        };
        let target = output.as_deref().unwrap_or(file);
        let action = write_named(target, &merged.content, before, &options)?;
        say(format!("{} {}", past(action), one_line(target, usize::MAX)));
        if output.is_none() {
            ready();
        }
    }
    let listing = Listing::new(file, &versions, language_of(file).json(), &solved);
    if has_json {
        print_text(&listing.as_json(is_written, is_trial))?;
    } else if is_done && is_trial {
        print_bytes(&merged.content)?;
    } else {
        print_text(&listing.as_text(is_trial))?;
    }
    Ok(answer(merged))
}

fn told_open(solved: &Solved, choices: &Choices) -> String {
    let places = match solved.open.len() {
        0 => return told(&solved.merged.outcome),
        count => plural(count, "place"),
    };
    match &solved.rest {
        Some(reason) => {
            format!("both sides changed {places} in different ways, and more has to be repaired by hand: {reason}")
        }
        None if choices.is_empty() => {
            format!(
                "both sides changed {places} in different ways, choose with --ours PATH and --theirs PATH in one call"
            )
        }
        None => format!("{places} without a side left, so nothing was written"),
    }
}

/// The open places with their entry in each version.
pub(super) struct Listing<'a> {
    file: &'a str,
    trees: Vec<(&'static str, Tree<'a>)>,
    solved: &'a Solved,
}

/// The lines of an entry, counted from 1.
struct Part<'a> {
    /// The line of its key.
    line: usize,
    kind: String,
    /// The first line with the comments directly above the key.
    first: usize,
    lines: Vec<&'a str>,
}

impl<'a> Listing<'a> {
    pub(super) fn new(file: &'a str, versions: &'a [Version; 3], json: Json, solved: &'a Solved) -> Listing<'a> {
        let trees = ["base", "ours", "theirs"].into_iter().zip(versions);
        let trees = trees.filter_map(|(name, version)| Some((name, parse_as(decode(&version.content).ok()?, json))));
        Listing {
            file,
            trees: trees.collect(),
            solved,
        }
    }

    /// The entry in each version, `None` if it is not there.
    fn parts(&self, open: &OpenPlace) -> impl Iterator<Item = (&'static str, Option<Part<'a>>)> {
        self.trees.iter().map(|(name, tree)| (*name, part(tree, open)))
    }

    /// One line for each place. A trial also shows the lines of both sides.
    pub(super) fn as_text(&self, with_values: bool) -> String {
        const MOST: usize = 8;
        let mut text = String::new();
        for open in &self.solved.open {
            let sides = || self.parts(open).filter(|(name, _)| *name != "base");
            let told = sides().map(|(name, part)| match part {
                Some(part) => format!("line {} of {name}", part.line),
                None => format!("gone in {name}"),
            });
            text += &format!("{}: {}\n", shown_place(open), told.collect::<Vec<_>>().join(", "));
            for (name, part) in sides().filter(|_| with_values) {
                let Some(part) = part else { continue };
                for (number, line) in (part.first..).zip(&part.lines).take(MOST) {
                    text += &format!("  {name:<6} {number:>4} | {line}\n");
                }
                if part.lines.len() > MOST {
                    text += &format!("  {name:<6} and {} more\n", plural(part.lines.len() - MOST, "line"));
                }
            }
        }
        text
    }

    /// The lines are only for a trial, because a password could be in them, and the log of a build server can be public.
    pub(super) fn as_json(&self, is_written: bool, with_values: bool) -> String {
        let open = self.solved.open.iter().map(|open| {
            let what = if open.is_comment { "comment" } else { "value" };
            let mut fields = vec![
                format!("\"file\": {}", json::string(self.file)),
                format!("\"path\": {}", json::string(&open.place.to_string())),
                format!("\"what\": \"{what}\""),
            ];
            for (name, part) in self.parts(open) {
                let part = part.map(|part| {
                    let text = json::string(&part.lines.join("\n"));
                    let text = if with_values {
                        format!(", \"text\": {text}")
                    } else {
                        String::new()
                    };
                    format!(
                        "{{\"line\": {}, \"type\": {}{text}}}",
                        part.line,
                        json::string(&part.kind)
                    )
                });
                fields.push(format!("\"{name}\": {}", part.unwrap_or_else(|| "null".into())));
            }
            format!("{{{}}}", fields.join(", "))
        });
        let reason = match &self.solved.merged.outcome {
            Outcome::Conflict(_) if !self.solved.open.is_empty() => self.solved.rest.as_ref(),
            Outcome::Conflict(reason) | Outcome::Mistake(reason) => Some(reason),
            _ => None,
        };
        let changes: Vec<&Change> = match &self.solved.merged.outcome {
            Outcome::Entries(changes) => changes.iter().collect(),
            Outcome::Chosen { chosen, others } => chosen.iter().chain(others).collect(),
            _ => Vec::new(),
        };
        let changes = changes.into_iter().map(|change| {
            let by = match change.by {
                Side::Ours => "ours",
                Side::Theirs => "theirs",
                Side::Both => "both",
            };
            format!("{{\"place\": {}, \"by\": \"{by}\"}}", json::string(&change.place))
        });
        format!(
            "{{\n  \"written\": {is_written},\n  \"open\": {},\n  \"reason\": {},\n  \"changes\": {}\n}}\n",
            list(&open.collect::<Vec<_>>()),
            reason.map_or_else(|| "null".into(), |reason| json::string(reason)),
            list(&changes.collect::<Vec<_>>())
        )
    }
}

fn part<'a>(tree: &Tree<'a>, open: &OpenPlace) -> Option<Part<'a>> {
    let path = tree.locate(0, &open.place).ok()?;
    let found = tree.find(0, &path).ok()?;
    let line = tree.line_number(&found);
    let end = tree.node(found.value).span.end;
    let last = if open.is_comment {
        line
    } else {
        tree.line(end).max(line)
    };
    let lines: Vec<&str> = tree.text().lines().collect();
    let is_comment = |line: &&&str| {
        let marks = if tree.is_json() { &["//", "/*", "*"][..] } else { &["#"] };
        marks.iter().any(|mark| line.trim_start().starts_with(mark))
    };
    let above = lines.get(..line - 1)?.iter().rev().take_while(is_comment).count();
    Some(Part {
        line,
        kind: tree.type_name(tree.resolve(found.value).ok()?),
        first: line - above,
        lines: lines.get(line - 1 - above..last)?.to_vec(),
    })
}

fn list(objects: &[String]) -> String {
    match objects {
        [] => "[]".into(),
        objects => format!("[\n    {}\n  ]", objects.join(",\n    ")),
    }
}
