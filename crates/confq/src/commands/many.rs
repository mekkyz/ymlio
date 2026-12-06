//! The same change in many files, in all of them or in none.

use super::again::Again;
use super::changes::{ChangedValue, Changing, Request, Work, similar_key};
use super::generated::{is_generated, say_generated};
use super::json_changes::Report;
use super::new_keys::{self, NewKeys, UnknownKey};
use super::one_file::{Count, FileChange, Lacking};
use super::own_comments::say_warnings;
use super::questions::{none_has, none_has_document};
use super::schema_files::from_disk;
use super::targets::needs_create;
use crate::command_line::{Call, example, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::files::{Options, Planned};
use crate::input::{STANDARD_INPUT, Source, settle, settle_folder, shown_name, yaml_of};
use crate::language::{is_toml_name, parse_named};
use crate::output::{one_line, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use crate::places::{Wanted, misses_star};
use crate::search::{FoundFile, find_yaml, fixed_folder, is_pattern, no_yaml_in, settings_for, stored_name};
use crate::spelling::{as_condition, instead_of, no_language};
use crate::writing::write_all;
use confq_core::program::PROGRAM;
use confq_core::suggest::{from_other_tools, needs_language};
use confq_core::text::{on_one_line, visible};
use confq_core::{Advice, Note, Path, Settings, Step, Tree, json};
use std::path::Path as Folder;

/// How many notes of the same kind there are at most.
const MOST_SHOWN: usize = 5;

/// True if the word means several files.
pub(super) fn is_several(word: &str) -> bool {
    let place = Folder::new(word);
    word != STANDARD_INPUT && place.is_dir() || is_pattern(word) && !place.exists()
}

/// Changes all YAML files of a folder or a pattern.
pub(super) fn change_files(call: &Call, word: &str, request: &Request) -> Result<Answer> {
    if request.choice.has_document() {
        return Err(request.choice.no_document_of_several(call));
    }
    if request.options.creates_path && !request.choice.has_conditions() && !request.steps.iter().all(Work::has_star) {
        let message = "--create needs --where or a [*] for several files, so that not every file gets the new value";
        let around = request.steps.iter().find_map(example_condition(word));
        let condition = around.unwrap_or_else(|| "kind=Deployment".into());
        let command = call.with(&format!("--where {condition}"));
        return Err(Failure::wrong_use(message).tip(example(format!("such as {command}"))));
    }
    if request
        .steps
        .iter()
        .any(|work| matches!(work.wanted(), Wanted::Line { .. }))
    {
        let message = "a line leads to a value of one file only, so name a path";
        return Err(Failure::wrong_use(message));
    }
    let folder = if Folder::new(word).is_dir() {
        word.to_string()
    } else {
        fixed_folder(word)
    };
    if !request.is_trial {
        settle_folder(&folder)?;
    }
    let (mut files, mut left_out) = find_yaml(call, word)?;
    if !request.is_trial && settle_all(&files)? {
        (files, left_out) = find_yaml(call, word)?;
    }
    if files.is_empty() {
        return Err(no_yaml_in(call, word));
    }
    let (mut changes, mut failures, mut count) = (Vec::new(), Vec::new(), Count::new(request));
    let (mut links, mut report) = (0, Report::default());
    left_out.iter().for_each(|link| report.skip(link, "link"));
    for file in &files {
        if is_link(file) {
            links += 1;
            report.skip(&file.place, "link");
            say_note(format!(
                "{} is a symbolic link and is left out, name it alone to change it",
                file.place
            ));
            continue;
        }
        match prepare(call, file, request, &mut count) {
            Ok(change) => changes.extend(change),
            Err(failure) => failures.push(failure),
        }
    }
    say_templates(&count.templates);
    say_without_yaml(&count.without_yaml);
    count.templates.iter().for_each(|file| report.skip(file, "template"));
    count.without_yaml.iter().for_each(|file| report.skip(file, "no-yaml"));
    let looked_at = files.len() - links - count.templates.len() - count.without_yaml.len();
    if !failures.is_empty() {
        say(format!(
            "nothing was written, because of {}",
            plural(failures.len(), "file")
        ));
        Failure::all(failures)?;
    }
    if let Err(failure) = check(call, request, &count, (word, looked_at)) {
        let mut again = Again::new(request);
        for file in files.iter().filter(|file| !is_link(file)) {
            let Some(source) = Source::read_one_of_many(call, &file.place)? else {
                continue;
            };
            if let Some(tree) = source.tree_unless_template()? {
                again.look(&tree);
            }
        }
        again.explain(shown_name(word), failure)?;
        if request.has_json {
            report.print(false)?;
        }
        say(summary(&changes, &count, request, looked_at));
        return Ok(Answer::Fine);
    }
    count.say_idle(request, word);
    let mut elsewhere = 0;
    for change in &changes {
        let is_shown = |note: &&Note| {
            let is_elsewhere = note.advice == Some(Advice::ChangeOthers);
            elsewhere += usize::from(is_elsewhere);
            !is_elsewhere || elsewhere <= MOST_SHOWN
        };
        say_notes(&change.place, change.after.notes.iter().filter(is_shown));
    }
    if elsewhere > MOST_SHOWN {
        let more = plural(elsewhere - MOST_SHOWN, "more file");
        say_note(format!("{more} with the old name in other places"));
    }
    let generated = changes.iter().filter(|change| is_generated(&change.before));
    say_generated(&generated.map(|change| change.place.clone()).collect::<Vec<_>>());
    let warnings = changes.iter().map(|change| {
        let warnings = change.after.warnings.as_slice();
        (change.place.as_str(), warnings, change.hides_values)
    });
    say_warnings(warnings);
    if !request.has_tag() {
        say_lacking(&count.lacking, request);
    }
    if !request.is_trial && !changes.is_empty() {
        write(&folder, &changes)?;
    }
    let (mut new_keys, read) = (NewKeys::default(), from_disk(call));
    let look = |change: &FileChange| {
        let texts = (change.before.as_str(), change.after.text.as_str());
        new_keys.look(Some(&read), &change.place, texts, &change.after.changes)
    };
    let unknown: Vec<UnknownKey> = changes.iter().flat_map(look).collect();
    if request.has_json {
        changes.iter().for_each(|change| report.add(change, request.is_trial));
        report.add_unknown(&unknown);
        report.print(!request.is_trial && !changes.is_empty())?;
    } else if request.is_trial {
        print_bytes(as_list(&changes, |value| value.line.clone(), with_values).as_bytes())?;
    } else if !changes.is_empty() {
        say_changes(&changes);
    }
    if changes.is_empty() {
        count.say_left_out(request, word);
    }
    say(summary(&changes, &count, request, looked_at));
    new_keys::say(&unknown);
    Ok(Answer::Fine)
}

/// The failure if there is nothing to change in any file.
fn check(call: &Call, request: &Request, count: &Count, (word, files): (&str, usize)) -> Result<()> {
    if let Some(mistake) = count.mistake(call, request) {
        return Err(mistake.in_file(word));
    }
    let mut missing = count.failures(call, request, (word, Some(files)));
    missing.extend(not_found(call, request, count, (word, files)));
    Failure::all(missing)?;
    count.check_images(call, request, word)
}

fn is_link(file: &FoundFile) -> bool {
    std::fs::symlink_metadata(&file.place).is_ok_and(|found| found.file_type().is_symlink())
}

pub(super) fn say_templates(templates: &[String]) {
    match templates {
        [] => {}
        [template] => say_note(format!("{template} is a template and is left out")),
        _ => say_note(format!("{} are templates and are left out", some_of(templates, 3))),
    }
}

pub(super) fn say_without_yaml(files: &[String]) {
    match files {
        [] => {}
        [file] => say_note(format!("{} has no YAML at the top and is left out", on_one_line(file))),
        _ => say_note(format!(
            "{} have no YAML at the top and are left out",
            on_one_line(&some_of(files, 3))
        )),
    }
}

/// Names the documents and entries that are meant and do not have the value.
pub(super) fn say_lacking(documents: &[Lacking], request: &Request) {
    let adds = request.steps.iter().any(Work::is_set);
    let advice = if adds { ", --create adds it" } else { "" };
    for lacking in documents.iter().take(MOST_SHOWN) {
        let line = lacking.line.map(|line| format!(":{line}")).unwrap_or_default();
        let place = match &lacking.entry {
            Some(entry) => format!("{}: {entry}", lacking.file),
            None => format!("{}{line}", lacking.file),
        };
        say_note(if request.steps.len() == 1 {
            format!("{place} does not have this value and stays as it is{advice}")
        } else {
            // another path of the same call can change it
            format!("{place} has no {}{advice}", lacking.wanted)
        });
    }
    if documents.len() > MOST_SHOWN {
        say_note(format!("{} more do not have it", documents.len() - MOST_SHOWN));
    }
}

/// Prepares the changes of one file. `None` if nothing in it changes.
fn prepare(call: &Call, file: &FoundFile, request: &Request, count: &mut Count) -> Result<Option<FileChange>> {
    let Some(source) = Source::read_one_of_many(call, &file.place)? else {
        count.without_yaml.push(file.place.clone());
        return Ok(None);
    };
    request.check_language(&source)?;
    let Some(tree) = source.tree_unless_template()? else {
        count.templates.push(file.place.clone());
        return Ok(None);
    };
    let changing = Changing {
        call,
        source: &source,
        tree: &tree,
        request,
        is_one_of_several: true,
    };
    changing.prepare(count)
}

/// What `--where` can ask for, for a pattern such as `*.toml` or `.env*`. These files have no `kind` to choose them by.
fn example_condition(word: &str) -> impl Fn(&Work) -> Option<String> {
    let settings = settings_for(word);
    let is_env = settings.is_some_and(Settings::is_env);
    let has_tables = is_toml_name(word) || settings.is_some();
    move |work| {
        if is_env {
            return Some("HOST".into());
        }
        let Work::Set { wanted, .. } = work else { return None };
        let path: Path = wanted.address().filter(|_| has_tables)?.to_string().parse().ok()?;
        let around = path.split_last()?.0.to_string();
        (!around.is_empty()).then(|| shell_word(&around))
    }
}

/// The failure if none of the files has one of the paths without a star.
fn not_found(call: &Call, request: &Request, count: &Count, (word, files): (&str, usize)) -> Option<Failure> {
    let conditions = request.choice.conditions();
    let mut missing = Vec::new();
    for (seen, work) in count.seen.iter().zip(&request.steps) {
        let Wanted::Path { typed, address } = work.wanted() else {
            continue;
        };
        if address.count_stars() > 0 || seen.has_target {
            continue;
        }
        if seen.lacking > 0 && work.can_add() && conditions.wants_missing(address) {
            let message = needs_create(&plural(seen.lacking, "document"), seen.lacking, address);
            return Some(Failure::new(message).tip(call.create_adds_it()));
        }
        if seen.left_out == 0 {
            missing.push(typed.as_str());
        }
    }
    let wanted = missing.join(", ");
    let first = missing.first().copied()?;
    if needs_language(first) {
        return Some(no_language());
    }
    if conditions.is_empty() {
        let failure = Failure::new(none_has(word, files, &wanted));
        let other = from_other_tools(first).filter(|right| right.count_stars() > 0);
        if let Some(right) = other {
            return Some(failure.tip(instead_of(call, first, &right)));
        }
        let address = first.parse().ok();
        let condition = address.and_then(|address| as_condition(call, first, &address));
        let failure = failure.tip(format!("check the path with '{PROGRAM} paths FILE'"));
        let around = request.steps.iter().find_map(example_condition(word));
        let adds_it = |around| {
            let command = call.with(&format!("--create --where {around}"));
            example(format!("{command} adds it to every file with {around}"))
        };
        let failure = failure.tip(around.map(adds_it).unwrap_or_default());
        return Some(failure.tip(condition.unwrap_or_default()));
    }
    let Some(lacking) = count.lacking.iter().find(|lacking| lacking.entry.is_none()) else {
        let failure = Failure::new(none_has_document(word, files, &conditions.in_words()));
        let failure = failure.has_other_value(count.has_other_value);
        let tip = count.close_condition(call, request).or_else(|| count.similar.clone());
        return Some(failure.tip(tip.unwrap_or_default()));
    };
    let failure = Failure::new(conditions.no_document_has(&wanted));
    let adds = request.steps.iter().any(Work::is_set);
    let text = std::fs::read_to_string(&lacking.file).unwrap_or_default();
    let tree = parse_named(&lacking.file, yaml_of(&lacking.file, &text));
    let is_star = || {
        first
            .parse()
            .is_ok_and(|address| misses_star(&tree, lacking.document, &address))
    };
    Some(match similar_path(&tree, lacking.document, first) {
        Some(similar) => failure.tip(call.did_you_mean(first, &similar)),
        None if adds && !is_star() => failure.tip(call.create_adds_it()),
        None => failure,
    })
}

fn similar_path(tree: &Tree, document: usize, wanted: &str) -> Option<String> {
    let path: Path = wanted.parse().ok()?;
    if let Some((similar, _)) = similar_key(tree, document, &path) {
        let (around, _) = path.split_last()?;
        return Some(around.join(Step::Key(similar)).to_string());
    }
    let similar = confq_core::suggest::paths(tree, document, &path);
    similar.first().map(ToString::to_string)
}

/// What happened to a value, without the value.
fn without_values(value: &ChangedValue) -> String {
    match (&value.old, &value.new) {
        _ if value.name.is_some() || value.to.is_some() => with_values(value),
        (Some(_), Some(_)) => "changed".into(),
        (None, None) => "sorted".into(),
        (None, _) => "new".into(),
        (Some(_), None) => "removed".into(),
    }
}

/// The list for `--dry-run` with a `.env` file.
pub(super) fn names(changes: &[FileChange]) -> String {
    as_list(changes, |value| value.line.clone(), without_values)
}

/// Lists what was changed. The values are not shown, because one could be a password in the public log of a build server.
pub(super) fn say_changes(changes: &[FileChange]) {
    // the file is written, so whoever looks there finds the new lines
    let line = |value: &ChangedValue| value.line_after.as_ref().unwrap_or(&value.line).clone();
    say_line(as_list(changes, line, without_values).trim_end_matches('\n'));
}

/// One line for each value, such as `k8s/shop.yml:12  spec.replicas  1 -> 3`.
fn as_list(
    changes: &[FileChange],
    line: fn(&ChangedValue) -> String,
    what_changed: fn(&ChangedValue) -> String,
) -> String {
    let in_file = |change: &'_ FileChange| {
        let place = change.place.clone();
        let rows = change.values.iter();
        rows.map(|value| {
            (
                format!("{place}:{}", line(value)),
                value.path.to_string(),
                if change.hides_values {
                    without_values(value)
                } else {
                    what_changed(value)
                },
            )
        })
        .collect::<Vec<_>>()
    };
    let rows: Vec<_> = changes.iter().flat_map(in_file).collect();
    let widest = |texts: &mut dyn Iterator<Item = &String>| texts.map(|text| text.chars().count()).max();
    let place_width = widest(&mut rows.iter().map(|row| &row.0)).unwrap_or_default();
    let path_width = widest(&mut rows.iter().map(|row| &row.1)).unwrap_or_default();
    let line = |(place, path, what): &(String, String, String)| {
        let line = format!("{place:<place_width$}  {path:<path_width$}  {what}");
        visible(line.trim_end()).into_owned() + "\n"
    };
    rows.iter().map(line).collect()
}

const LONGEST: usize = 60;

fn with_values(value: &ChangedValue) -> String {
    if let Some(name) = &value.name {
        let has_blanks = name.trim() != name || name.contains(char::is_control);
        let shown = if has_blanks { json::string(name) } else { name.clone() };
        return format!("renamed to {}", one_line(&shown, LONGEST));
    }
    if let Some(to) = &value.to {
        return format!("moved to {to}");
    }
    match (&value.old, &value.new) {
        (Some(old), Some(new)) => old_and_new(old, new),
        (None, Some(new)) => format!("new: {}", one_line(new, LONGEST)),
        (Some(old), None) => format!("removed: {}", one_line(old, LONGEST)),
        (None, None) => "sorted".into(),
    }
}

/// A long beginning that both values have is left out if the difference would be cut off.
fn old_and_new(old: &str, new: &str) -> String {
    const BEFORE_DIFFERENCE: usize = 20;
    let (short_old, short_new) = (one_line(old, LONGEST), one_line(new, LONGEST));
    if short_old != short_new {
        return format!("{short_old} -> {short_new}");
    }
    // such as a value instead of its alias
    if old == new {
        return format!("{short_old}, written in another way");
    }
    let (old, new) = (one_line(old, usize::MAX), one_line(new, usize::MAX));
    if old == new {
        return format!("{short_old}, with other blanks");
    }
    let same = old.chars().zip(new.chars()).take_while(|(old, new)| old == new).count();
    let end = |text: &str| {
        let end: String = text.chars().skip(same.saturating_sub(BEFORE_DIFFERENCE)).collect();
        format!("…{}", one_line(&end, LONGEST))
    };
    format!("{} -> {}", end(&old), end(&new))
}

fn summary(changes: &[FileChange], count: &Count, request: &Request, files: usize) -> String {
    let values: usize = changes.iter().map(|change| change.values.len()).sum();
    if values == 0 && count.same == 0 {
        return format!("nothing to change in {}", plural(files, "file"));
    }
    let (verb, end) = if request.is_trial {
        ("would change", ". Nothing was written.")
    } else {
        ("changed", "")
    };
    let mut parts = vec![format!(
        "{} in {} {verb}",
        plural(values, "value"),
        plural(changes.len(), "file")
    )];
    if count.same > 0 {
        let verb = if count.same == 1 { "is" } else { "are" };
        parts.push(format!("{} {verb} so already", count.same));
    }
    if count.other_files > 0 {
        let verb = if count.other_files == 1 { "has" } else { "have" };
        let conditions = request.choice.conditions();
        let what = if conditions.is_empty() {
            "no such value".to_string()
        } else if conditions.has_without() || request.has_star() {
            "nothing to change".to_string()
        } else {
            format!("no document {}", conditions.in_words())
        };
        parts.push(format!("{} {verb} {what}", plural(count.other_files, "file")));
    }
    parts.join(", ") + end
}

/// Takes back what a stopped run did to these files. True if there was something.
fn settle_all(files: &[FoundFile]) -> Result<bool> {
    files
        .iter()
        .try_fold(false, |is_settled, file| Ok(settle(&file.place)? || is_settled))
}

fn write(folder: &str, changes: &[FileChange]) -> Result<()> {
    // "k8s//a" and "k8s/a" are the same
    let name = |place: &str| {
        let place = Folder::new(place);
        stored_name(&place.strip_prefix(folder).unwrap_or(place).to_string_lossy())
    };
    let planned = changes
        .iter()
        .map(|change| Planned::file(name(&change.place), change.after.text.as_str()).made_from(change.before.as_str()));
    write_all(Folder::new(folder), planned.collect(), &Options::default())?;
    Ok(())
}
