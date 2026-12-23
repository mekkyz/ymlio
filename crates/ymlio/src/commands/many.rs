//! The same change in many files, in all of them or in none.

use super::changes::{ChangedValue, Request, Work, about_value, broken_value, check_value, delete_all, similar_key};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{Options, Planned};
use crate::input::{Source, settle, settle_folder};
use crate::output::{one_line, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use crate::places::{Choice, Wanted, has_value, misses_star};
use crate::search::{FoundFile, find_yaml, fixed_folder, is_pattern, stored_name};
use crate::writing::write_all;
use std::collections::HashSet;
use std::path::Path as Folder;
use ymlio_core::lint::lint;
use ymlio_core::text::visible;
use ymlio_core::{Address, Editor, NodeId, Note, Path, Step, Tree, parse};

/// True if the word means several files.
pub(super) fn is_several(word: &str) -> bool {
    let place = Folder::new(word);
    place.is_dir() || is_pattern(word) && !place.exists()
}

struct FileChange {
    place: String,
    before: String,
    after: String,
    values: Vec<ChangedValue>,
    notes: Vec<Note>,
}

/// A document that `--where` chose and that does not have the value.
struct Lacking {
    file: String,
    document: usize,
    /// The line where it starts, if the file has several documents.
    line: Option<usize>,
}

#[derive(Default)]
struct Count {
    /// Files without a document that is meant.
    other_files: usize,
    /// Values that are already right.
    same: usize,
    lacking: Vec<Lacking>,
    /// The numbers of the paths that at least one file has.
    found: HashSet<usize>,
    templates: Vec<String>,
    /// The command with a value for `--where` that one of the files has.
    similar: Option<String>,
}

/// Changes all YAML files of a folder or a pattern.
pub(super) fn change_files(call: &Call, word: &str, request: &Request) -> Result<Answer> {
    if request.choice.has_document() {
        let message = "--document is for one file, use --where for several";
        return Err(Failure::wrong_use(message));
    }
    if request.options.creates_path && !request.choice.has_conditions() {
        let message = "--create needs --where for several files, so that not every file gets the new value";
        let command = call.with("--where kind=Deployment");
        return Err(Failure::wrong_use(message).tip(format!("such as {command}")));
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
    let mut files = find_yaml(call, word)?;
    if !request.is_trial && settle_all(&files)? {
        files = find_yaml(call, word)?;
    }
    if files.is_empty() {
        return Err(Failure::new(format!("there are no .yml or .yaml files in {word}")));
    }
    let (mut changes, mut failures, mut count) = (Vec::new(), Vec::new(), Count::default());
    for file in &files {
        if std::fs::symlink_metadata(&file.place).is_ok_and(|found| found.file_type().is_symlink()) {
            say_note(format!(
                "{} is a symbolic link and is left out, name it alone to change it",
                file.place
            ));
            continue;
        }
        match change_file(call, file, request, &mut count) {
            Ok(change) => changes.extend(change),
            Err(failure) => failures.push(failure),
        }
    }
    say_templates(&count.templates);
    if !failures.is_empty() {
        say(format!(
            "nothing was written, because of {}",
            plural(failures.len(), "file")
        ));
        Failure::all(failures)?;
    }
    let missing = missing_paths(request, &count.found);
    if !missing.is_empty() {
        return Err(not_found(call, request, &count, files.len(), &missing));
    }
    for change in &changes {
        say_notes(&change.place, &change.notes);
    }
    let adds = request.steps.iter().any(|work| matches!(work, Work::Set { .. }));
    say_lacking(&count.lacking, if adds { ", --create adds it" } else { "" });
    let list = as_list(&changes);
    if request.is_trial {
        print_bytes(list.as_bytes())?;
    } else if !changes.is_empty() {
        write(&folder, &changes)?;
        say_line(list.trim_end_matches('\n'));
    }
    say(summary(&changes, &count, request));
    Ok(Answer::Fine)
}

fn say_templates(templates: &[String]) {
    match templates {
        [] => {}
        [template] => say_note(format!("{template} is a template and is left out")),
        _ => say_note(format!("{} are templates and are left out", some_of(templates, 3))),
    }
}

fn say_lacking(documents: &[Lacking], advice: &str) {
    const MOST_SHOWN: usize = 5;
    for lacking in documents.iter().take(MOST_SHOWN) {
        let line = lacking.line.map(|line| format!(":{line}")).unwrap_or_default();
        let place = format!("{}{line}", lacking.file);
        say_note(format!("{place} does not have this value and stays as it is{advice}"));
    }
    if documents.len() > MOST_SHOWN {
        say_note(format!("{} more do not have it", documents.len() - MOST_SHOWN));
    }
}

/// Prepares the changes of one file. `None` if nothing in it changes.
fn change_file(call: &Call, file: &FoundFile, request: &Request, count: &mut Count) -> Result<Option<FileChange>> {
    let source = Source::read(call, &file.place)?;
    let read = source.tree();
    let is_template = match &read {
        Ok(tree) => tree.is_template(),
        // broken as it is, but perhaps not after it has run
        Err(_) => lint(source.text.as_bytes(), &[]).is_ok_and(|report| report.template.is_some()),
    };
    if is_template {
        count.templates.push(file.place.clone());
        return Ok(None);
    }
    let tree = read?;
    let in_file = |problem| Failure::from(problem).in_file(&file.place);
    let has_no_match = request.choice.matching(&tree).map_err(in_file)?.is_empty();
    if count.similar.is_none() && request.choice.has_conditions() && has_no_match {
        count.similar = request.choice.similar_condition(call, &tree);
    }
    let mut editor = Editor::new(&tree).map_err(in_file)?;
    let mut values = Vec::new();
    let (mut is_meant, mut deleted) = (false, Vec::new());
    for (number, work) in request.steps.iter().enumerate() {
        let Wanted::Path { typed, address } = work.wanted() else {
            continue;
        };
        // an earlier step may have added the place of this one, but paths to delete belong to the old text
        let text = editor.text().to_string();
        let again = (number > 0 && matches!(work, Work::Set { .. })).then(|| parse(&text));
        let now = again.as_ref().unwrap_or(&tree);
        let meant = meant(&request.choice, now, address).map_err(in_file)?;
        is_meant |= !meant.having.is_empty() || !meant.lacking.is_empty();
        if meant.having.len() > 1 && !request.choice.has_conditions() && !request.choice.has_all() {
            let message = format!("{} documents have {typed}", meant.having.len());
            return Err(Failure::new(message)
                .in_file(&file.place)
                .tip("choose some of them with --where, such as --where kind=Deployment")
                .tip("--all-documents changes all of them"));
        }
        let mut found = meant.having;
        for document in meant.lacking {
            match tree.locate(document, address) {
                Ok(path) if request.options.creates_path => found.push((document, path)),
                _ => count.lacking.push(Lacking {
                    file: file.place.clone(),
                    document,
                    line: (tree.documents().len() > 1).then(|| tree.document_title(document).line),
                }),
            }
        }
        if !found.is_empty() {
            count.found.insert(number);
        }
        let old_value = |document, path: &Path| {
            let found = now.find(document, path).ok()?;
            Some((line_of(now, found.value), text_of(now, document, path)))
        };
        let Work::Set { wanted, value } = work else {
            for (document, path) in found {
                let (line, old) = old_value(document, &path).unzip();
                values.push(ChangedValue {
                    line: line.unwrap_or(1),
                    path: path.to_string(),
                    old,
                    new: None,
                });
                deleted.push((document, path));
            }
            continue;
        };
        if found.is_empty() {
            continue;
        }
        for (document, path) in &found {
            check_value(call, &source, now, (*document, path), wanted, value, request.options)?;
        }
        let result = editor.set_in_documents(&found, value, request.options).map(drop);
        result.map_err(|(_, problem)| {
            broken_value(call, &source, request, value, &problem)
                .unwrap_or_else(|| in_file(about_value(call, request, value, problem)))
        })?;
        let after = editor.text().to_string();
        let after = parse(&after);
        for (document, path) in found {
            if document_text(now, document) == document_text(&after, document) {
                count.same += 1;
                continue;
            }
            let (line, old) = old_value(document, &path).unzip();
            let path = new_path(&after, document, &path);
            let new = text_of(&after, document, &path);
            let added = || after.find(document, &path).map(|found| line_of(&after, found.value));
            values.push(ChangedValue {
                line: line.or_else(|| added().ok()).unwrap_or(1),
                path: path.to_string(),
                old,
                new: Some(new),
            });
        }
    }
    count.other_files += usize::from(!is_meant);
    if values.is_empty() {
        return Ok(None);
    }
    delete_all(&mut editor, deleted).map_err(in_file)?;
    let changed = editor.finish().map_err(in_file)?;
    let is_worth_saying = |note: &Note| !note.message.ends_with("is a new key");
    Ok(Some(FileChange {
        place: file.place.clone(),
        before: source.text.clone(),
        after: changed.text,
        values,
        notes: changed.notes.into_iter().filter(is_worth_saying).collect(),
    }))
}

/// The documents that are meant.
struct Meant {
    having: Vec<(usize, Path)>,
    lacking: Vec<usize>,
}

fn meant(choice: &Choice, tree: &Tree, address: &Address) -> ymlio_core::Result<Meant> {
    // a new item has no value yet, so its list is looked for
    let list = address.list_of_new_item();
    let looked_for = list.as_ref().unwrap_or(address);
    let mut meant = Meant {
        having: Vec::new(),
        lacking: Vec::new(),
    };
    for document in choice.matching(tree)? {
        let is_there = has_value(tree, document, looked_for)?;
        match tree.locate(document, address) {
            Ok(path) if is_there => meant.having.push((document, path)),
            _ if choice.has_conditions() => meant.lacking.push(document),
            _ => {}
        }
    }
    Ok(meant)
}

/// The place of a new item is only known after it is there.
fn new_path(after: &Tree, document: usize, path: &Path) -> Path {
    let Some((list, Step::NewItem)) = path.split_last() else {
        return path.clone();
    };
    let found = after.find(document, &list).and_then(|found| after.resolve(found.value));
    let count = found.map(|list| after.children(list).count()).unwrap_or_default();
    list.join(Step::Index(count.saturating_sub(1)))
}

fn line_of(tree: &Tree, value: NodeId) -> usize {
    tree.place(tree.node(value).outer_start).line
}

/// Everything up to the next document, also the comments behind the last value.
fn document_text<'text>(tree: &Tree<'text>, number: usize) -> &'text str {
    let start = |number: usize| {
        tree.documents()
            .get(number)
            .map(|document| document.span.start as usize)
    };
    let end = start(number + 1).unwrap_or(tree.text().len());
    tree.text().get(start(number).unwrap_or(0)..end).unwrap_or_default()
}

fn text_of(tree: &Tree, document: usize, path: &Path) -> String {
    tree.get(document, path).map(|shown| shown.text).unwrap_or_default()
}

/// The paths that none of the files has.
fn missing_paths<'request>(request: &'request Request, found: &HashSet<usize>) -> Vec<&'request str> {
    let steps = request.steps.iter().enumerate();
    let missing = steps.filter(|(number, _)| !found.contains(number));
    let typed = missing.filter_map(|(_, work)| match work.wanted() {
        Wanted::Path { typed, .. } => Some(typed.as_str()),
        Wanted::Line { .. } => None,
    });
    typed.collect()
}

fn not_found(call: &Call, request: &Request, count: &Count, files: usize, missing: &[&str]) -> Failure {
    let files = plural(files, "file");
    let wanted = missing.join(", ");
    let conditions = request.choice.shown_conditions();
    if conditions.is_empty() {
        return Failure::new(format!("none of the {files} has {wanted}")).tip("check the path with 'ymlio paths FILE'");
    }
    let Some(lacking) = count.lacking.first() else {
        let failure = Failure::new(format!("none of the {files} has a document with {conditions}"));
        return failure.tip(count.similar.clone().unwrap_or_default());
    };
    let failure = Failure::new(format!("no document with {conditions} has {wanted}"));
    let adds = request.steps.iter().any(|work| matches!(work, Work::Set { .. }));
    let first = missing.first().copied().unwrap_or_default();
    let text = std::fs::read_to_string(&lacking.file).unwrap_or_default();
    let tree = parse(&text);
    let is_star = || {
        first
            .parse()
            .is_ok_and(|address| misses_star(&tree, lacking.document, &address))
    };
    match similar_path(&tree, lacking.document, first) {
        Some(similar) => failure.tip(call.did_you_mean(first, &similar)),
        None if adds && !is_star() => failure.tip(format!("{} adds it", call.with("--create"))),
        None => failure,
    }
}

fn similar_path(tree: &Tree, document: usize, wanted: &str) -> Option<String> {
    let path: Path = wanted.parse().ok()?;
    if let Some((similar, _)) = similar_key(tree, document, &path) {
        let (around, _) = path.split_last()?;
        return Some(around.join(Step::Key(similar)).to_string());
    }
    let similar = ymlio_core::suggest::paths(tree, document, &path);
    similar.first().map(ToString::to_string)
}

/// One line for each value, such as `k8s/shop.yml:12  spec.replicas  1 -> 3`.
fn as_list(changes: &[FileChange]) -> String {
    let in_file = |change: &'_ FileChange| {
        let place = change.place.clone();
        let rows = change.values.iter();
        rows.map(|value| {
            (
                format!("{place}:{}", value.line),
                value.path.clone(),
                what_changed(value),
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

fn what_changed(value: &ChangedValue) -> String {
    match (&value.old, &value.new) {
        (Some(old), Some(new)) => old_and_new(old, new),
        (None, Some(new)) => format!("new: {}", one_line(new, LONGEST)),
        (Some(old), None) => format!("removed: {}", one_line(old, LONGEST)),
        (None, None) => String::new(),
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

fn summary(changes: &[FileChange], count: &Count, request: &Request) -> String {
    let values: usize = changes.iter().map(|change| change.values.len()).sum();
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
        let what = match request.choice.shown_conditions() {
            conditions if conditions.is_empty() => "no such value".to_string(),
            conditions => format!("no document with {conditions}"),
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
        .map(|change| Planned::file(name(&change.place), change.after.as_str()).made_from(change.before.as_str()));
    write_all(Folder::new(folder), planned.collect(), &Options::default())?;
    Ok(())
}
