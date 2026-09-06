//! `ymlio check`: do a file and its parts still match?

use super::parts::{PartFiles, PartOptions, about_twin, open_folder, parts_of, read_part};
use super::{Entry, Group, NO_VALUES, json_format, language, no_values, wants_json, yaml_file};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, joined, without_old_header};
use crate::output::{plural, print_bytes, say, say_tip};
use crate::places::Named;
use clap::{Arg, Command, ValueHint};
use std::path::Path;
use ymlio_core::compare::{Data, Difference, MOST_DIFFERENCES, compare};
use ymlio_core::text::visible;
use ymlio_core::{PartFormat, PlannedFile, Tree, json};

pub(super) const ENTRY: Entry = Entry {
    name: "check",
    group: Some(Group::TakeApart),
    line: "do a file and its parts still match?",
    summary: "Check that a file and its parts match",
    text: "
Compares the parts in DIR with the ones that 'ymlio split' would write. Use the
same --at, --by, --name and --json as for the split. Without DIR it is this
folder.

  ~ the value in FILE -> the value in the part
  + only in the part    - only in FILE    > at another place

With --no-values, only the paths are shown, as for the public log of a build
server.

YAML and JSON are compared by meaning, so a changed comment is no difference.
'ymlio combine' with --into and --dry-run shows it. Other texts have to be the
same. Nothing is written.

The exit code is 1 if a part is missing or different, or if a file in DIR has no
entry in FILE. 'ymlio combine DIR --into FILE' brings FILE to the state of DIR,
'ymlio split FILE -o DIR --force' does the opposite.",
    usage: "FILE [DIR] [OPTIONS]",
    examples: "
  ymlio check compose.yml services --at services
  ymlio check k8s.yml k8s",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command.arg(yaml_file()).arg(
        Arg::new("folder")
            .value_name("DIR")
            .value_hint(ValueHint::DirPath)
            .help("The folder with the parts"),
    );
    PartOptions::flags(command)
        .arg(no_values())
        .arg(json_format("How to show the answer"))
        .arg(language())
}

enum Misfit {
    Missing {
        place: String,
        is_folder: bool,
    },
    OtherText {
        place: String,
        line: usize,
    },
    Different {
        place: String,
        differences: Vec<Difference>,
        is_complete: bool,
    },
    Unreadable {
        place: String,
    },
    New {
        place: String,
        /// The part whose name differs only in capital letters.
        twin: Option<String>,
    },
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let folder = call.value("folder").unwrap_or_else(|| ".".into());
    let (has_json, has_values) = (wants_json(call)?, !call.has(NO_VALUES));
    let named = Named::read(&word);
    let options = PartOptions::of(call, &word, &named)?;
    let mut source = Source::read(call, &named.file)?;
    source.text = without_old_header(&source.text).to_string();
    let tree = source.tree_for_parts(call, options.format)?;
    let plan = options.plan(call, &source, &tree, &[])?;
    open_folder(call, &folder, true)?;
    let (mut misfits, mut failures) = (Vec::new(), Vec::new());
    for file in plan.files() {
        match compare_part(&options, &tree, &folder, file) {
            Ok(misfit) => misfits.extend(misfit),
            Err(failure) => {
                misfits.push(Misfit::Unreadable {
                    place: joined(&folder, &file.name),
                });
                failures.push(failure);
            }
        }
    }
    for name in plan.folders() {
        if !Path::new(&folder).join(name).is_dir() {
            misfits.push(Misfit::Missing {
                place: joined(&folder, name),
                is_folder: true,
            });
        }
    }
    let different = misfits.len();
    let mut json_tip = None;
    if failures.is_empty() {
        let found = PartFiles::read(call, options.format, &plan, &source.name, &folder)?;
        found.say_left_out(&source.name);
        json_tip = found.json_tip(call, &source);
        misfits.extend(found.added.iter().map(|name| Misfit::New {
            place: joined(&folder, name),
            twin: None,
        }));
        misfits.extend(found.twins.into_iter().map(|(place, twin)| Misfit::New {
            place,
            twin: Some(twin),
        }));
    }
    let name = source.shown_name();
    let is_nothing_there = different == plan.files().len() + plan.folders().len()
        && misfits
            .iter()
            .all(|misfit| matches!(misfit, Misfit::Missing { .. } | Misfit::New { .. }));
    let is_other_split = failures.is_empty() && is_nothing_there && misfits.len() > different;
    if is_other_split {
        let place = options.probable_place(&source, &tree, &folder).flatten();
        let command = place.map(|place| {
            let place = shell_word(&place.to_string());
            format!(", here probably {}", call.with(&format!("--at {place}")))
        });
        say_tip(format!(
            "use the same --at, --by and --name as for the split{}",
            command.unwrap_or_default()
        ));
    }
    let json_tip = json_tip.filter(|_| is_nothing_there);
    json_tip.iter().for_each(say_tip);
    if has_json {
        print_bytes(as_json(&misfits, plan.files().len() + plan.folders().len(), has_values).as_bytes())?;
    } else {
        let text: String = misfits.iter().map(|misfit| as_text(misfit, name, has_values)).collect();
        print_bytes(visible(&text).as_bytes())?;
    }
    Failure::all(failures)?;
    let parts = parts_of(&plan);
    let verb = |count: usize| if count == 1 { "is" } else { "are" };
    if different > 0 {
        say(format!(
            "{name}: {different} of {parts} {} missing or different",
            verb(different)
        ));
    }
    let added = misfits.len() - different;
    if added > 0 {
        say(format!("{} in {folder} {} new", plural(added, "file"), verb(added)));
    }
    if !misfits.is_empty() {
        if !is_other_split && json_tip.is_none() && source.name != STANDARD_INPUT {
            let place = options.place(call, &source, &tree)?;
            let (back, again) = (
                options.way_back(&source.name, &folder, place.as_ref()),
                options.way_there(&source.name, &folder, place.as_ref()),
            );
            say_tip(format!("{back} puts the parts into {name}"));
            say_tip(format!("{again} writes the parts again"));
        }
        return Ok(Answer::Different);
    }
    say(format!("{name} fits, {parts} checked"));
    Ok(Answer::Fine)
}

fn compare_part(options: &PartOptions, tree: &Tree, folder: &str, file: &PlannedFile) -> Result<Option<Misfit>> {
    let place = joined(folder, &file.name);
    let Some(found) = read_part(folder, &file.name)? else {
        return Ok(Some(Misfit::Missing {
            place,
            is_folder: false,
        }));
    };
    let expected = &file.part.text;
    if *expected == found {
        return Ok(None);
    }
    if file.mark.is_some() {
        let same = expected
            .bytes()
            .zip(found.bytes())
            .take_while(|(one, two)| one == two)
            .count();
        let line = 1 + expected.bytes().take(same).filter(|byte| *byte == b'\n').count();
        return Ok(Some(Misfit::OtherText { place, line }));
    }
    let old = match options.format {
        PartFormat::Yaml => ymlio_core::parse(expected),
        PartFormat::Json => tree.read_part(expected),
    };
    let new = options.part_tree(tree, &place, &found)?;
    let in_part = |problem: ymlio_core::Problem| Failure::from(problem).in_file(&place);
    let report = compare(&Data::read(&old).map_err(in_part)?, &Data::read(&new).map_err(in_part)?);
    Ok((!report.differences.is_empty()).then_some(Misfit::Different {
        place,
        differences: report.differences,
        is_complete: report.is_complete,
    }))
}

fn as_text(misfit: &Misfit, name: &str, has_values: bool) -> String {
    match misfit {
        Misfit::Missing { place, is_folder: true } => format!("{place}: the folder is missing\n"),
        Misfit::Missing { place, .. } => format!("{place}: the file is missing\n"),
        // the failure says it
        Misfit::Unreadable { .. } => String::new(),
        Misfit::OtherText { place, line } => format!("{place}: the text is different from line {line} on\n"),
        Misfit::New {
            place,
            twin: Some(twin),
        } => format!("{}\n", about_twin(place, twin)),
        Misfit::New { place, twin: None } => format!("{place}: the file has no entry in {name}\n"),
        Misfit::Different {
            place,
            differences,
            is_complete,
        } => {
            if !is_complete {
                say(format!(
                    "there are more differences, only the first {MOST_DIFFERENCES} are shown"
                ));
            }
            let line = |difference| format!("{place}: {}\n", super::diff::one_line(difference, has_values));
            differences.iter().map(line).collect()
        }
    }
}

fn as_json(misfits: &[Misfit], parts: usize, has_values: bool) -> String {
    let object = |misfit: &Misfit| {
        let (place, what, more) = match misfit {
            Misfit::Missing { place, .. } => (place, "missing", String::new()),
            Misfit::Unreadable { place } => (place, "unreadable", String::new()),
            Misfit::New { place, .. } => (place, "new", String::new()),
            Misfit::OtherText { place, line } => (place, "different", format!(",\n      \"line\": {line}")),
            Misfit::Different { place, differences, .. } => {
                let list = super::diff::json_list(differences, "        ", has_values);
                (place, "different", format!(",\n      \"differences\": {list}"))
            }
        };
        format!(
            "    {{\n      \"file\": {},\n      \"problem\": \"{what}\"{more}\n    }}",
            json::string(place)
        )
    };
    let objects: Vec<_> = misfits.iter().map(object).collect();
    let list = if objects.is_empty() {
        "[]".to_string()
    } else {
        format!("[\n{}\n  ]", objects.join(",\n"))
    };
    format!(
        "{{\n  \"fits\": {},\n  \"parts\": {parts},\n  \"problems\": {list}\n}}\n",
        misfits.is_empty()
    )
}
