//! Changes of values in one file, for `set` and `delete`.

use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, settle};
use crate::output::{one_line, print_text, say_notes};
use crate::places::{Choice, Wanted};
use crate::preview::Changes;
use crate::writing::save;
use ymlio_core::suggest::{from_other_tools, typing_mistake};
use ymlio_core::{
    Changed, Editor, Kind, NodeId, Note, Path, Problem, ReadAs, SetOptions, Step, Style, Tree, delete_order,
    is_go_action, parse,
};

/// What happens to a value.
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

/// Everything that one call wants to change.
pub(super) struct Request {
    pub(super) steps: Vec<Work>,
    pub(super) choice: Choice,
    pub(super) options: SetOptions,
    pub(super) is_trial: bool,
}

/// One value that is different now, for the list of `--dry-run` over many files.
pub(super) struct ChangedValue {
    /// Its line in the old text, or in the new one if it is new.
    pub(super) line: usize,
    pub(super) path: String,
    pub(super) old: Option<String>,
    pub(super) new: Option<String>,
}

/// Makes all changes in one file, or none of them.
pub(super) fn change_file(call: &Call, name: &str, request: &Request) -> Result<Answer> {
    if !request.is_trial {
        settle(name)?;
    }
    let source = Source::read(call, name)?;
    let tree = source.tree()?;
    let changed = apply(call, &source, &tree, request)?;
    say_notes(source.shown_name(), &plain_notes(&tree, changed.notes.clone()));
    if request.is_trial {
        Changes::new(&source.text, &changed.text).print(source.shown_name())?;
    } else if name == STANDARD_INPUT {
        print_text(&changed.text)?;
    } else {
        save(name, &source.text, &changed.text)?;
    }
    Ok(Answer::Fine)
}

/// The second parser reads no templates at all, so its reason says nothing about this one.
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
                    let result = editor.set(*document, path, value, request.options).map(drop);
                    result.map_err(|problem| {
                        if let Some(failure) = broken_value(source, value, &problem) {
                            return failure;
                        }
                        explain(call, source, now, request, wanted, (found.len(), *document), problem)
                    })?;
                }
            }
            // all paths are the ones of the file as it is now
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

/// Deletes values so that the numbers of list items stay right.
pub(super) fn delete_all(editor: &mut Editor, mut deleted: Vec<(usize, Path)>) -> ymlio_core::Result<()> {
    deleted.sort();
    while let Some((document, _)) = deleted.last().cloned() {
        let paths: Vec<Path> = deleted
            .extract_if(.., |(number, _)| *number == document)
            .map(|(_, path)| path)
            .collect();
        for path in delete_order(&paths) {
            editor.delete(document, &path)?;
        }
    }
    Ok(())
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
            message: format!("{}, use --create to add them", problem.message),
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

/// Says that the new value itself is broken, and not the file.
fn broken_value(source: &Source, value: &str, problem: &Problem) -> Option<Failure> {
    let tree = parse(value);
    let first = tree.problems().first()?;
    let is_it = problem.message.ends_with(first.message.as_str());
    let message = format!("the new value: this is not valid YAML: {first}");
    is_it.then(|| Failure::new(message).in_file(source.shown_name()).tip(&first.hint))
}

/// Refuses a new key that looks like a typing mistake, and a single value in place of a whole map.
pub(super) fn check_value(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    wanted: &Wanted,
    value: &str,
    options: SetOptions,
) -> Result<()> {
    let name = source.shown_name();
    if let Ok(found) = tree.find(document, path) {
        if let Some(action) = tree.bare_action(found.value) {
            let is_go = is_go_action(action);
            if is_go || options.read_as == ReadAs::LikeBefore {
                let line = tree.place(tree.node(found.value).span.start).line;
                let message = format!(
                    "{path}: the template action {} on line {line} belongs to this value",
                    one_line(action, 60)
                );
                let failure = Failure::new(message).in_file(name);
                return Err(if is_go {
                    failure.tip("change the template itself")
                } else {
                    let words = [name, &path.to_string(), action].map(shell_word).join(" ");
                    failure
                        .tip(format!("ymlio set {words} --text puts it in quotes"))
                        .tip(format!("{} replaces it", call.with("--yaml")))
                });
            }
        }
        let count = entries(tree, found.value);
        if count > 0 && options.read_as == ReadAs::LikeBefore && is_single(value) && !path.is_empty() {
            let (what, word) = if tree.node(found.value).kind == Kind::Map {
                ("a map", "key")
            } else {
                ("a list", "item")
            };
            let message = format!(
                "{path} is {what} with {}, and {} would replace all of it",
                crate::output::plural(count, word),
                one_line(value, 30)
            );
            return Err(Failure::new(message)
                .in_file(name)
                .tip(format!("{} replaces it", call.with("--yaml"))));
        }
        return Ok(());
    }
    if options.creates_path {
        return Ok(());
    }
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
    let message = format!("there is no key {key}, and it looks like a typing mistake of {similar}");
    Err(Failure::new(message)
        .in_file(name)
        .tip(call.did_you_mean(typed, &right))
        .tip("--create adds it as a new key"))
}

/// The key next to a new one that was probably meant, and the new one.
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

fn entries(tree: &Tree, value: NodeId) -> usize {
    match tree.node(value).kind {
        Kind::Map => tree.entries(value).count(),
        Kind::List => tree.children(value).count(),
        Kind::Scalar | Kind::Alias => 0,
    }
}

/// True for the text of one value that is no map, no list, no alias and not empty.
fn is_single(value: &str) -> bool {
    let tree = parse(value);
    let root = tree.documents().first().and_then(|document| document.root);
    tree.problems().is_empty()
        && tree.documents().len() == 1
        && root.is_some_and(|root| {
            let node = tree.node(root);
            node.kind == Kind::Scalar && node.style != Style::Empty && !tree.tag(root).ends_with(":null")
        })
}
