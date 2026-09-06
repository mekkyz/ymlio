//! `ymlio combine DIR --into FILE`: puts parts back into the file they come from.

use super::parts::{PartFiles, PartOptions, about_twin, open_folder};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, joined, settle, valid_part, without_old_header};
use crate::language::parse_named;
use crate::output::{say, say_notes};
use crate::places::Named;
use crate::preview::Changes;
use crate::writing::save;
use ymlio_core::{PartAction, PartChange, PartFormat, Problem, PutBackOptions};

pub(super) fn run(call: &Call, words: &[String]) -> Result<Answer> {
    let word = call.value("into").unwrap_or_default();
    if word.is_empty() || word == STANDARD_INPUT {
        return Err(Failure::wrong_use("--into needs the name of the file to change"));
    }
    let [folder] = words else {
        return Err(Failure::wrong_use(
            "--into takes one folder with all parts, and not single files",
        ));
    };
    let named = Named::read(&word);
    let options = PartOptions::of(call, &word, &named)?;
    let is_trial = call.has("dry-run");
    if !is_trial {
        settle(&named.file)?;
    }
    let whole = Source::read(call, &named.file)?;
    let body = without_old_header(&whole.text);
    let header = whole.text.get(..whole.text.len() - body.len()).unwrap_or_default();
    let source = Source {
        name: named.file.clone(),
        text: body.to_string(),
        ..Source::default()
    };
    let tree = source.tree_for_parts(call, options.format)?;
    let plan = options.plan(call, &source, &tree, &[])?;
    let place = options.place(call, &source, &tree)?;
    open_folder(call, folder, is_trial)?;
    if !is_trial {
        for file in plan.files() {
            settle(&joined(folder, &file.name))?;
        }
    }
    let parts = PartFiles::read(call, options.format, &plan, &source.name, folder)?;
    parts.say_left_out(&source.name);
    let is_yaml = options.format == PartFormat::Yaml;
    for file in parts.files.iter().filter(|file| is_yaml && !file.is_text) {
        let tree = parse_named(&file.name, &file.text);
        if tree.problems().is_empty() {
            valid_part(&joined(folder, &file.name), &file.text)?;
        }
    }
    let twins = parts.twins.iter();
    let failures = twins.map(|(place, part)| Failure::new(about_twin(place, part)));
    Failure::all(failures.collect())?;
    let back = options.with(&source.name, place.as_ref(), &[], |split| {
        tree.put_back(
            &parts.files,
            &PutBackOptions {
                split: *split,
                deletes_missing: call.has("delete"),
                folders: &parts.folders,
            },
        )
    });
    let back = back.map_err(|problem| {
        let given = parts.files.iter().filter(|file| !file.is_text);
        let mut given = given.map(|file| (joined(folder, &file.name), &file.text));
        let broken = given.find_map(|(name, text)| options.part_tree(&tree, &name, text).err());
        let json_tip = parts.json_tip(call, &source);
        broken.unwrap_or_else(|| explain(call, &source, folder, problem, json_tip))
    })?;
    if is_yaml && source.tree()?.is_json() {
        let after = parse_named(&source.name, &back.changed.text);
        if !after.is_json() || !after.problems().is_empty() {
            let message = "this file would not be JSON any more, because the parts are YAML";
            let tip = "write every text in the parts in double quotes, or split the file again with --json";
            return Err(Failure::new(message).in_file(source.shown_name()).tip(tip));
        }
    }
    let text = format!("{header}{}", back.changed.text);
    for change in &back.parts {
        say(describe(folder, change));
    }
    say_notes(&source.name, &back.changed.notes);
    if is_trial {
        Changes::new(&whole.text, &text).print(&source.name)?;
        return Ok(Answer::Fine);
    }
    save(&source.name, &whole.text, &text)?;
    Ok(Answer::Fine)
}

fn explain(call: &Call, source: &Source, folder: &str, problem: Problem, json_tip: Option<String>) -> Failure {
    let name = &source.name;
    match problem.code {
        "no-parts" => {
            let first = problem.message.rsplit(' ').next().unwrap_or_default();
            Failure::new(format!(
                "{folder} has none of the parts of {name}, the first would be {first}. \
                 Check the folder, and use the same --at, --by and --name as for the split"
            ))
            .tip(json_tip.unwrap_or_default())
        }
        "missing-parts" => {
            let what = &problem.message;
            let (them, entries) = if what.starts_with("the part ") {
                ("it", "its entry")
            } else {
                ("them", "their entries")
            };
            let message =
                format!("in {folder}: {what}. Bring {them} back, or use --delete to remove {entries} from {name}");
            let flags = if call.has("dry-run") {
                "--delete"
            } else {
                "--delete --dry-run"
            };
            Failure::new(message).tip(format!("{} shows what would go", call.with(flags)))
        }
        _ => Failure::from(problem).in_file(name),
    }
}

fn describe(folder: &str, change: &PartChange) -> String {
    let file = joined(folder, &change.name);
    let entry = if change.path.is_empty() {
        format!("document {}", change.document + 1)
    } else {
        change.path.to_string()
    };
    let line = change
        .place
        .map(|place| format!(" (line {})", place.line))
        .unwrap_or_default();
    match change.action {
        PartAction::Added => format!("new: {entry} from {file}"),
        PartAction::Removed => format!("removed: {entry}{line}, because {file} is gone"),
        PartAction::Replaced => format!("replaced: {entry}{line} with {file}"),
    }
}
