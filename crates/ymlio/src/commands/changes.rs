//! Changes of values, for `set` and `delete`.

use super::many;
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, settle};
use crate::output::{one_line, plural, print_text, say_notes};
use crate::places::{Choice, Wanted};
use crate::preview::Changes;
use crate::writing::save;
use std::collections::BTreeMap;
use ymlio_core::suggest::{from_other_tools, typing_mistake};
use ymlio_core::{
    Changed, Editor, Kind, NodeId, Note, Path, Problem, ReadAs, SetOptions, Step, Style, Tree, delete_order,
    is_go_action, parse,
};

pub(super) enum Work {
    Set { wanted: Wanted, value: String },
    Delete { wanted: Wanted },
}

impl Work {
    pub(super) fn wanted(&self) -> &Wanted {
        let (Work::Set { wanted, .. } | Work::Delete { wanted }) = self;
        wanted
    }
}

pub(super) struct Request {
    pub(super) steps: Vec<Work>,
    pub(super) choice: Choice,
    pub(super) options: SetOptions,
    pub(super) is_trial: bool,
}

/// One line in the list of changes in many files.
pub(super) struct ChangedValue {
    /// Its line in the old text, or in the new one if it is new.
    pub(super) line: usize,
    pub(super) path: String,
    pub(super) old: Option<String>,
    pub(super) new: Option<String>,
}

/// Changes one file, or all files of a folder or a pattern.
pub(super) fn change(call: &Call, word: &str, request: &Request) -> Result<Answer> {
    if many::is_several(word) {
        many::change_files(call, word, request)
    } else {
        change_file(call, word, request)
    }
}

fn change_file(call: &Call, name: &str, request: &Request) -> Result<Answer> {
    if !request.is_trial {
        settle(name)?;
    }
    let source = Source::read(call, name)?;
    let tree = source.tree()?;
    let changed = apply(call, &source, &tree, request)?;
    finish(&source, &tree, changed, request.is_trial)
}

/// Saves the new text, prints it for standard input, or only shows what would change.
pub(super) fn finish(source: &Source, tree: &Tree, changed: Changed, is_trial: bool) -> Result<Answer> {
    say_notes(source.shown_name(), &plain_notes(tree, changed.notes));
    if is_trial {
        Changes::new(&source.text, &changed.text).print(source.shown_name())?;
    } else if source.name == STANDARD_INPUT {
        print_text(&changed.text)?;
    } else {
        save(&source.name, &source.text, &changed.text)?;
    }
    Ok(Answer::Fine)
}

/// The second parser reads no templates, so its own reason would only confuse.
pub(super) fn plain_notes(tree: &Tree, mut notes: Vec<Note>) -> Vec<Note> {
    for note in notes
        .iter_mut()
        .filter(|note| tree.is_template() && note.message.starts_with("the second parser "))
    {
        note.message = "this is a template, so only one of the two parsers could check the change".into();
    }
    notes
}

fn apply(call: &Call, source: &Source, tree: &Tree, request: &Request) -> Result<Changed> {
    let in_file = |problem: Problem| Failure::from(problem).in_file(source.shown_name());
    let mut editor = Editor::new(tree).map_err(in_file)?;
    let mut deleted: Vec<(usize, Path)> = Vec::new();
    for (number, step) in request.steps.iter().enumerate() {
        match step {
            Work::Set { wanted, value } => {
                // an earlier step may have added the place of this one
                let text = editor.text().to_string();
                let again = (number > 0).then(|| parse(&text));
                let now = again.as_ref().unwrap_or(tree);
                let found = request
                    .choice
                    .several(call, source, now, wanted, request.options.creates_path)?;
                for (document, path) in &found {
                    check_value(call, source, now, (*document, path), wanted, value, request.options)?;
                }
                let result = editor.set_in_documents(&found, value, request.options).map(drop);
                result.map_err(|(document, problem)| {
                    if let Some(failure) = broken_value(source, value, &problem) {
                        return failure;
                    }
                    let problem = about_star(problem, value, request.options.read_as);
                    explain(call, source, now, request, wanted, (found.len(), document), problem)
                })?;
            }
            // paths to delete belong to the old text
            Work::Delete { wanted } => {
                let found = request.choice.several(call, source, tree, wanted, false)?;
                for (document, path) in found {
                    tree.find(document, &path)
                        .map_err(|problem| request.choice.explain(call, source, tree, wanted, problem))?;
                    deleted.push((document, path));
                }
            }
        }
    }
    delete_all(&mut editor, deleted).map_err(in_file)?;
    editor.finish().map_err(in_file)
}

/// Deletes from the end, so that the numbers of the other list items stay right.
pub(super) fn delete_all(editor: &mut Editor, deleted: Vec<(usize, Path)>) -> ymlio_core::Result<()> {
    let mut paths: BTreeMap<usize, Vec<Path>> = BTreeMap::new();
    for (document, path) in deleted {
        paths.entry(document).or_default().push(path);
    }
    for paths in paths.values_mut() {
        *paths = delete_order(paths);
        paths.reverse();
    }
    loop {
        // one path of each document at a time
        let documents = paths.iter_mut().rev();
        let next: Vec<_> = documents
            .filter_map(|(document, paths)| Some((*document, paths.pop()?)))
            .collect();
        if next.is_empty() {
            return Ok(());
        }
        editor.delete_in_documents(&next).map_err(|(_, problem)| problem)?;
    }
}

fn explain(
    call: &Call,
    source: &Source,
    tree: &Tree,
    request: &Request,
    wanted: &Wanted,
    (count, document): (usize, usize),
    problem: Problem,
) -> Failure {
    if problem.code == "missing-steps" {
        let similar = Problem {
            code: "no-such-key",
            message: format!("{}, --create adds all of it", problem.message),
            place: None,
            hint: String::new(),
        };
        return request.choice.explain(call, source, tree, wanted, similar);
    }
    let problem = if count > 1 {
        Problem {
            message: format!("document {}: {}", document + 1, problem.message),
            ..problem
        }
    } else {
        problem
    };
    request.choice.explain(call, source, tree, wanted, problem)
}

/// The failure if the new value itself is broken, and not the file.
fn broken_value(source: &Source, value: &str, problem: &Problem) -> Option<Failure> {
    let tree = parse(value);
    let first = tree.problems().first()?;
    let is_it = problem.message.ends_with(first.message.as_str());
    let message = format!("the new value: this is not valid YAML: {first}");
    is_it.then(|| Failure::new(message).in_file(source.shown_name()).tip(&first.hint))
}

/// `*.txt` alone is often meant as a text.
pub(super) fn about_star(problem: Problem, value: &str, read_as: ReadAs) -> Problem {
    let is_in_question = problem.code == "unknown-alias" && problem.hint.contains("in quotes");
    let tree = parse(value);
    let root = tree.documents().first().and_then(|document| document.root);
    let is_alone = root.is_some_and(|root| tree.node(root).kind == Kind::Alias);
    if read_as != ReadAs::LikeBefore || !is_in_question || !is_alone {
        return problem;
    }
    Problem {
        hint: "put the text in quotes or use --text if the * belongs to it, otherwise check the name".into(),
        ..problem
    }
}

/// Refuses what is probably a mistake: a new key with a typo, or a single value in place of a whole map.
pub(super) fn check_value(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    wanted: &Wanted,
    value: &str,
    options: SetOptions,
) -> Result<()> {
    match tree.find(document, path) {
        Ok(found) => {
            check_action(call, source, tree, path, found.value, options.read_as)?;
            if options.read_as == ReadAs::LikeBefore && !path.is_empty() {
                check_collection(call, source, tree, path, found.value, value)?;
            }
            Ok(())
        }
        Err(_) if options.creates_path => Ok(()),
        Err(_) => check_new_key(call, source, tree, (document, path), wanted),
    }
}

fn check_action(call: &Call, source: &Source, tree: &Tree, path: &Path, old: NodeId, read_as: ReadAs) -> Result<()> {
    let Some(action) = tree.bare_action(old) else {
        return Ok(());
    };
    let is_go = is_go_action(action);
    if !is_go && read_as != ReadAs::LikeBefore {
        return Ok(());
    }
    let line = tree.place(tree.node(old).span.start).line;
    let message = format!(
        "{path}: the template action {} on line {line} belongs to this value",
        one_line(action, 60)
    );
    let name = source.shown_name();
    let failure = Failure::new(message).in_file(name);
    if is_go {
        return Err(failure.tip("change the template itself"));
    }
    let words = [name, &path.to_string(), action].map(shell_word).join(" ");
    Err(failure
        .tip(format!("ymlio set {words} --text puts it in quotes"))
        .tip(format!("{} replaces it", call.with("--yaml"))))
}

fn check_collection(call: &Call, source: &Source, tree: &Tree, path: &Path, old: NodeId, value: &str) -> Result<()> {
    let (what, count) = match tree.node(old).kind {
        Kind::Map => ("a map", plural(tree.entries(old).count(), "key")),
        Kind::List => ("a list", plural(tree.children(old).count(), "item")),
        Kind::Scalar | Kind::Alias => return Ok(()),
    };
    if tree.children(old).next().is_none() || !is_single(value) {
        return Ok(());
    }
    let value = one_line(value, 30);
    let message = format!("{path} is {what} with {count}, and {value} would replace all of it");
    Err(Failure::new(message)
        .in_file(source.shown_name())
        .tip(format!("{} replaces it", call.with("--yaml"))))
}

fn check_new_key(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    wanted: &Wanted,
) -> Result<()> {
    let name = source.shown_name();
    let typed = match wanted {
        Wanted::Path { typed, .. } | Wanted::Line { typed, .. } => typed,
    };
    if let Some(meant) = from_other_tools(typed).filter(|meant| tree.find(document, meant).is_ok()) {
        return Err(
            Failure::new(format!("there is no key {path}, but there is something at {meant}"))
                .in_file(name)
                .tip(call.did_you_mean(typed, &meant.to_string()))
                .tip("--create adds it as a new key"),
        );
    }
    let Some((similar, key)) = similar_key(tree, document, path) else {
        return Ok(());
    };
    let right = path
        .split_last()
        .map(|(around, _)| around.join(Step::Key(similar.clone())));
    let right = right.map(|path| path.to_string()).unwrap_or_default();
    let message = format!("there is no key {key}, and it looks like a typo of {similar}");
    Err(Failure::new(message)
        .in_file(name)
        .tip(call.did_you_mean(typed, &right))
        .tip("--create adds it as a new key"))
}

/// The existing key that was probably meant, and the new one.
pub(super) fn similar_key(tree: &Tree, document: usize, path: &Path) -> Option<(String, String)> {
    let (around, last) = path.split_last()?;
    let key = last.as_key()?;
    let map = tree
        .find(document, &around)
        .and_then(|found| tree.resolve(found.value))
        .ok()?;
    let keys = tree
        .entries(map)
        .filter(|(key, _)| tree.node(*key).kind == Kind::Scalar);
    let keys: Vec<String> = keys.map(|(key, _)| tree.value(key).into_owned()).collect();
    let similar = typing_mistake(key, keys.iter().map(String::as_str))?;
    Some((similar.to_string(), key.to_string()))
}

fn is_single(value: &str) -> bool {
    let tree = parse(value);
    let root = tree.documents().first().and_then(|document| document.root);
    tree.problems().is_empty()
        && tree.documents().len() == 1
        && root.is_some_and(|root| {
            let node = tree.node(root);
            node.kind == Kind::Scalar && node.style != Style::Empty && !tree.is_tagged(root, "null")
        })
}
