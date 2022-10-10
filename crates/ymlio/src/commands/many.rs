//! The same changes in many files, all of them or none.

use super::changes::{ChangedValue, Request, Work, delete_all, similar_key};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{Options, Planned};
use crate::input::{Source, joined};
use crate::output::{one_line, plural, print_bytes, say, say_line, say_note, say_notes};
use crate::places::{Choice, Wanted};
use crate::search::{FoundFile, find_yaml, fixed_folder, is_pattern};
use crate::writing::write_all;
use std::path::Path as Folder;
use ymlio_core::text::visible;
use ymlio_core::{Address, Editor, Note, Path, Tree, parse};

/// True if the word stands for several files.
pub(super) fn is_several(word: &str) -> bool {
    let place = Folder::new(word);
    place.is_dir() || is_pattern(word) && !place.exists()
}

/// One file with its changes.
struct FileChange {
    place: String,
    before: String,
    after: String,
    values: Vec<ChangedValue>,
    notes: Vec<Note>,
}

#[derive(Default)]
struct Count {
    /// Files without a document that is meant.
    other_files: usize,
    /// Values that are already as they should be.
    same: usize,
    /// Documents that are meant and do not have the value.
    lacking: Vec<String>,
}

/// Changes all YAML files of a folder or a pattern.
pub(super) fn change_files(call: &Call, word: &str, request: &Request) -> Result<Answer> {
    if request.choice.has_document() {
        return Err(Failure::wrong_use(
            "--document is for one file, use --where for several",
        ));
    }
    let files = find_yaml(call, word)?;
    if files.is_empty() {
        return Err(Failure::new(format!("there are no .yml or .yaml files in {word}")));
    }
    let (mut changes, mut failures, mut count) = (Vec::new(), Vec::new(), Count::default());
    for file in &files {
        if std::fs::symlink_metadata(&file.place).is_ok_and(|found| found.file_type().is_symlink()) {
            say_note(format!(
                "{} is a symbolic link and left out, name it alone to change it",
                file.place
            ));
            continue;
        }
        match change_file(call, file, request, &mut count) {
            Ok(change) => changes.extend(change),
            Err(failure) => failures.push(failure),
        }
    }
    if !failures.is_empty() {
        let count = failures.len();
        let all = Failure::all(failures).err().unwrap_or_default();
        say(format!("nothing was written, because of {}", plural(count, "file")));
        return Err(all);
    }
    let values: usize = changes.iter().map(|change| change.values.len()).sum();
    if values == 0 && count.same == 0 {
        return Err(nothing_found(call, request, &count, files.len()));
    }
    for change in &changes {
        say_notes(&change.place, &change.notes);
    }
    let adds = request.steps.iter().any(|work| matches!(work, Work::Set { .. }));
    say_lacking(&count.lacking, if adds { ", --create adds it" } else { "" });
    let list = as_list(&changes);
    if request.is_trial {
        print_bytes(list.as_bytes())?;
    } else {
        write(word, &changes)?;
        say_line(list.trim_end_matches('\n'));
    }
    say(summary(&changes, &count, request));
    Ok(Answer::Fine)
}

/// Names documents that `--where` chose and that do not have the value.
fn say_lacking(places: &[String], advice: &str) {
    const MOST_SHOWN: usize = 5;
    for place in places.iter().take(MOST_SHOWN) {
        say_note(format!("{place} does not have this value and stays as it is{advice}"));
    }
    if places.len() > MOST_SHOWN {
        say_note(format!("{} more do not have it", places.len() - MOST_SHOWN));
    }
}

/// Works out the new text of one file. `None` if nothing in it is meant.
fn change_file(call: &Call, file: &FoundFile, request: &Request, count: &mut Count) -> Result<Option<FileChange>> {
    let source = Source::read(call, &file.place)?;
    let tree = source.tree()?;
    if tree.is_template() {
        say_note(format!("{} is a template and left out", file.place));
        return Ok(None);
    }
    let in_file = |problem| Failure::from(problem).in_file(&file.place);
    let mut editor = Editor::new(&tree).map_err(in_file)?;
    let mut values = Vec::new();
    let (mut is_meant, mut deleted) = (false, Vec::new());
    for (number, work) in request.steps.iter().enumerate() {
        let (Work::Set { wanted, .. } | Work::Delete { wanted }) = work;
        let Wanted::Path { typed, address } = wanted else {
            return Err(Failure::wrong_use(
                "a line leads to a value of one file only, so name a path",
            ));
        };
        let text = editor.text().to_string();
        let again = (number > 0 && matches!(work, Work::Set { .. })).then(|| parse(&text));
        let now = again.as_ref().unwrap_or(&tree);
        let group = group(&request.choice, now, address);
        is_meant |= !group.having.is_empty() || !group.lacking.is_empty();
        if group.having.len() > 1 && !request.choice.has_conditions() && !request.choice.has_all() {
            let message = format!("{} documents have {typed}", group.having.len());
            return Err(Failure::new(message)
                .in_file(&file.place)
                .tip("choose some of them with --where, such as --where kind=Deployment")
                .tip("--all-documents changes all of them"));
        }
        let mut found = group.having;
        let adds = request.options.creates_path && request.choice.has_conditions();
        for document in group.lacking {
            match tree
                .locate(document, address)
                .ok()
                .filter(|_| adds && matches!(work, Work::Set { .. }))
            {
                Some(path) => found.push((document, path)),
                None if request.choice.has_conditions() => count.lacking.push(title(&file.place, &tree, document)),
                None => {}
            }
        }
        for (document, path) in found {
            let old = now.find(document, &path).ok().map(|found| found.value);
            let line = old.map(|value| now.place(now.node(value).outer_start).line);
            let shown = old.map(|_| short(now, document, &path));
            match work {
                Work::Set { value, .. } => {
                    editor.set(document, &path, value, request.options).map_err(in_file)?;
                    let after = editor.text().to_string();
                    let after = parse(&after);
                    let path = new_path(&after, document, &path);
                    let new = short(&after, document, &path);
                    if shown.as_ref() == Some(&new) {
                        count.same += 1;
                        continue;
                    }
                    let added = || {
                        after
                            .find(document, &path)
                            .map(|found| after.place(after.node(found.value).outer_start).line)
                    };
                    values.push(ChangedValue {
                        line: line.or_else(|| added().ok()).unwrap_or(1),
                        path: path.to_string(),
                        old: shown,
                        new: Some(new),
                    });
                }
                Work::Delete { .. } => {
                    values.push(ChangedValue {
                        line: line.unwrap_or(1),
                        path: path.to_string(),
                        old: shown,
                        new: None,
                    });
                    deleted.push((document, path));
                }
            }
        }
    }
    count.other_files += usize::from(!is_meant);
    delete_all(&mut editor, deleted).map_err(in_file)?;
    let changed = editor.finish().map_err(in_file)?;
    let after = changed.text;
    Ok((after != source.text).then(|| FileChange {
        place: file.place.clone(),
        before: source.text.clone(),
        after,
        values,
        notes: changed
            .notes
            .into_iter()
            .filter(|note| !note.message.ends_with("is a new key"))
            .collect(),
    }))
}

/// The documents that are meant, with and without the value.
struct Meant {
    having: Vec<(usize, Path)>,
    lacking: Vec<usize>,
}

fn group(choice: &Choice, tree: &Tree, address: &Address) -> Meant {
    let list = address.list_of_new_item();
    let looked_for = list.as_ref().unwrap_or(address);
    let mut meant = Meant {
        having: Vec::new(),
        lacking: Vec::new(),
    };
    for document in choice.matching(tree) {
        let is_there = tree
            .locate(document, looked_for)
            .and_then(|path| tree.find(document, &path))
            .is_ok();
        match tree.locate(document, address) {
            Ok(path) if is_there => meant.having.push((document, path)),
            _ if choice.has_conditions() => meant.lacking.push(document),
            _ => {}
        }
    }
    meant
}

/// The place of a new item is only known after it is there.
fn new_path(after: &Tree, document: usize, path: &Path) -> Path {
    let Some((list, ymlio_core::Step::NewItem)) = path.split_last() else {
        return path.clone();
    };
    let found = after.find(document, &list).and_then(|found| after.resolve(found.value));
    let count = found.map(|list| after.children(list).count()).unwrap_or_default();
    list.join(ymlio_core::Step::Index(count.saturating_sub(1)))
}

fn short(tree: &Tree, document: usize, path: &Path) -> String {
    const LONGEST: usize = 60;
    let text = tree.get(document, path).map(|shown| shown.text).unwrap_or_default();
    one_line(&text, LONGEST)
}

fn title(place: &str, tree: &Tree, document: usize) -> String {
    let title = tree.document_title(document);
    if tree.documents().len() > 1 {
        format!("{place}:{}", title.line)
    } else {
        place.to_string()
    }
}

fn nothing_found(call: &Call, request: &Request, count: &Count, files: usize) -> Failure {
    let files = plural(files, "file");
    let wanted: Vec<&str> = request
        .steps
        .iter()
        .filter_map(|(Work::Set { wanted, .. } | Work::Delete { wanted })| match wanted {
            Wanted::Path { typed, .. } => Some(typed.as_str()),
            Wanted::Line { .. } => None,
        })
        .collect();
    let wanted = wanted.join(", ");
    let conditions = request.choice.shown_conditions();
    if conditions.is_empty() {
        return Failure::new(format!("none of the {files} has {wanted}")).tip("check the path with 'ymlio paths FILE'");
    }
    if count.lacking.is_empty() {
        return Failure::new(format!("none of the {files} has a document with {conditions}"));
    }
    let message = format!("no document with {conditions} has {wanted}");
    let similar = count.lacking.first().and_then(|place| similar_path(place, &wanted));
    match similar {
        Some(similar) => Failure::new(message).tip(call.did_you_mean(&wanted, &similar)),
        None => Failure::new(message).tip(format!("{} adds it", call.with("--create"))),
    }
}

/// Looks into one of the files for a path that was probably meant.
fn similar_path(place: &str, wanted: &str) -> Option<String> {
    let text = std::fs::read_to_string(place.split(':').next()?).ok()?;
    let tree = parse(&text);
    let path: Path = wanted.parse().ok()?;
    if let Some((similar, _)) = similar_key(&tree, 0, &path) {
        let (around, _) = path.split_last()?;
        return Some(around.join(ymlio_core::Step::Key(similar)).to_string());
    }
    ymlio_core::suggest::paths(&tree, 0, &path)
        .first()
        .map(ToString::to_string)
}

/// One line for each value, such as `k8s/shop.yml:12  spec.replicas  1 -> 3`.
fn as_list(changes: &[FileChange]) -> String {
    let rows = changes.iter().flat_map(|change| {
        change
            .values
            .iter()
            .map(move |value| (format!("{}:{}", change.place, value.line), value))
    });
    let rows: Vec<_> = rows.collect();
    let width = |length: &dyn Fn(&(String, &ChangedValue)) -> usize| rows.iter().map(length).max().unwrap_or_default();
    let place_width = width(&|row| row.0.chars().count());
    let path_width = width(&|row| row.1.path.chars().count());
    let mut text = String::new();
    for (place, value) in &rows {
        let what = match (&value.old, &value.new) {
            (Some(old), Some(new)) => format!("{old} -> {new}"),
            (None, Some(new)) => format!("new: {new}"),
            (Some(old), None) => format!("removed: {old}"),
            (None, None) => String::new(),
        };
        text.push_str(&visible(&format!(
            "{place:<place_width$}  {:<path_width$}  {what}",
            value.path
        )));
        text.push('\n');
    }
    text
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

fn write(word: &str, changes: &[FileChange]) -> Result<()> {
    let folder = if Folder::new(word).is_dir() {
        word.to_string()
    } else {
        fixed_folder(word)
    };
    let start = joined(&folder, "");
    let name = |place: &str| {
        let place = place.strip_prefix("./").unwrap_or(place);
        place
            .strip_prefix(start.as_str())
            .unwrap_or(place)
            .trim_start_matches('/')
            .to_string()
    };
    let planned = changes
        .iter()
        .map(|change| Planned::file(name(&change.place), change.after.as_str()).made_from(change.before.as_str()));
    write_all(Folder::new(&folder), planned.collect(), &Options::default())?;
    Ok(())
}
