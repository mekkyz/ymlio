//! Changes of values, for `set` and `delete`.

use super::again::Again;
use super::generated::{is_generated, say_generated};
use super::image_tag::NewTag;
use super::json_changes::Report;
use super::many::{self, is_several};
use super::new_keys::{self, NewKeys};
use super::one_file::Count;
use super::own_comments::{say_warnings, warnings_of};
use super::schema_files::from_disk;
use crate::command_line::{Call, example, shell_word};
use crate::failure::{Answer, Cause, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, language_of, refuse_other_languages, settle};
use crate::language::telling_name;
use crate::output::{one_line, plural, print_bytes, print_text, say, say_note, say_notes, some_of};
use crate::places::{Choice, Wanted, adds_keys, in_document, misses_star};
use crate::preview::Changes;
use crate::spelling::has_entries;
use crate::writing::{save, save_unseen};
use confq_core::program::PROGRAM;
use confq_core::suggest::{from_other_tools, paths, slip, typing_mistake};
use confq_core::{
    Action, Address, Change, Changed, Editor, Kind, Language, NodeId, Note, OwnComment, Path, Problem, ReadAs,
    SetOptions, Settings, SortOptions, Step, Style, Tree, delete_order, is_go_action, is_helm_action,
    is_package_in_toml, is_text_with_lines, json, parse, shown_action, still_named,
};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::str::FromStr;

/// The tip for the one of several entries that cannot change. An example has to leave it out.
pub(super) fn leave_out(
    call: &Call,
    tree: &Tree,
    address: &Address,
    places: &[(usize, Path)],
    stopped: &(usize, Path),
) -> String {
    let tip = "leave it out with --where or --without";
    let above = |(document, path): &(usize, Path)| Some((*document, path.split_last()?.0));
    let is_there = |(document, path): &(usize, Path)| tree.find(*document, path).is_ok();
    let (mut address, mut places, mut here) = (address.clone(), places.to_vec(), Some(stopped.clone()));
    while let Some(parent) = address.parent_behind_stars() {
        address = parent;
        places = places.iter().filter_map(above).collect();
        here = here.as_ref().and_then(above);
        if places.iter().any(is_there) && here.as_ref().is_some_and(|here| !is_there(here)) {
            return format!("{tip}, such as --where {}", shell_word(&address.to_string()));
        }
    }
    let kind = |number| tree.document_title(number).kind;
    let own = kind(stopped.0);
    let mut others = (0..tree.documents().len()).map(kind);
    let other = others.find(|kind| !kind.is_empty() && *kind != own);
    let is_folder = call.file().is_some_and(|word| is_several(&word));
    let usual = || (is_folder && !own.is_empty() && own != "Deployment").then(|| "Deployment".into());
    match other.or_else(usual) {
        Some(kind) => format!("{tip}, such as --where {}", shell_word(&format!("kind={kind}"))),
        None => tip.to_string(),
    }
}

/// What the text of a new value is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Form {
    /// What the flags of the call say.
    Asked,
    /// A text in JSON, for `confq mcp`. It becomes no number, unless there was one.
    Text,
    /// Anything else in JSON.
    Json,
}

#[derive(Clone)]
pub(super) enum Work {
    Set {
        wanted: Wanted,
        value: String,
        form: Form,
    },
    /// Changes only images that are there.
    Tag {
        wanted: Wanted,
        tag: NewTag,
    },
    Delete {
        wanted: Wanted,
    },
    Rename {
        wanted: Wanted,
        name: String,
    },
    Sort {
        wanted: Wanted,
        options: SortOptions,
    },
    Move {
        wanted: Wanted,
        to: Address,
    },
}

impl Work {
    pub(super) fn wanted(&self) -> &Wanted {
        let (Work::Set { wanted, .. }
        | Work::Tag { wanted, .. }
        | Work::Delete { wanted }
        | Work::Rename { wanted, .. }
        | Work::Sort { wanted, .. }
        | Work::Move { wanted, .. }) = self;
        wanted
    }

    /// The other ones never add a value.
    pub(super) fn is_set(&self) -> bool {
        matches!(self, Work::Set { .. })
    }

    pub(super) fn has_star(&self) -> bool {
        self.wanted().address().is_some_and(|address| address.count_stars() > 0)
    }

    /// `[**]` leads only to what is there.
    pub(super) fn can_add(&self) -> bool {
        let is_for_existing = |address: &Address| address.is_only_for_existing();
        self.is_set() && !self.wanted().address().is_some_and(is_for_existing)
    }

    /// True if one file gets this value also where it is missing.
    pub(super) fn creates(&self, request: &Request) -> bool {
        let wants_missing = |address| request.choice.conditions().wants_missing(address);
        self.is_set() && (request.options.creates_path || self.wanted().address().is_some_and(wants_missing))
    }
}

pub(super) struct Request {
    pub(super) steps: Vec<Work>,
    pub(super) choice: Choice,
    pub(super) options: SetOptions,
    pub(super) is_trial: bool,
    pub(super) has_json: bool,
    /// The new value is from `--stdin`, so it can be a password.
    pub(super) is_secret: bool,
}

impl Request {
    pub(super) fn has_star(&self) -> bool {
        self.steps.iter().any(Work::has_star)
    }

    pub(super) fn has_tag(&self) -> bool {
        self.steps.iter().any(|work| matches!(work, Work::Tag { .. }))
    }

    /// The same change at another path, and only where something is there.
    pub(super) fn with_other_path(&self, path: &Address, other: &Address) -> Request {
        let mut steps = self.steps.clone();
        for work in &mut steps {
            let (Work::Set { wanted, .. }
            | Work::Tag { wanted, .. }
            | Work::Delete { wanted }
            | Work::Rename { wanted, .. }
            | Work::Sort { wanted, .. }
            | Work::Move { wanted, .. }) = work;
            if wanted.address() == Some(path) {
                *wanted = Wanted::Path {
                    typed: other.to_string(),
                    address: other.clone(),
                };
            }
        }
        Request {
            steps,
            choice: self.choice.clone(),
            options: SetOptions {
                creates_path: false,
                ..self.options
            },
            is_trial: self.is_trial,
            has_json: self.has_json,
            is_secret: self.is_secret,
        }
    }

    /// Stops at TOML if a step only knows YAML and JSON.
    pub(super) fn check_language(&self, source: &Source) -> Result<()> {
        let settings = Settings::of(telling_name(&source.name), &source.text);
        let is_hcl = matches!(Language::of_name(telling_name(&source.name)), Language::Hcl(_));
        let is_for_yaml = |work: &Work| match work {
            Work::Move { .. } => true,
            Work::Sort { .. } => is_hcl || settings.is_some(),
            Work::Rename { .. } => is_hcl,
            _ => false,
        };
        if self.steps.iter().any(is_for_yaml) {
            refuse_other_languages(&source.name, &source.text)?;
        }
        let has_yaml = self.options.read_as == ReadAs::Yaml;
        if let Some(settings) = settings.filter(|_| has_yaml || self.has_tag()) {
            let flag = if has_yaml { "--yaml" } else { "--tag" };
            let message = format!(
                "{flag} does not work here, because every value of {} is a text",
                settings.language()
            );
            return Err(Failure::wrong_use(message).in_file(source.shown_name()));
        }
        Ok(())
    }

    pub(super) fn check_conditions(&self) -> Result<()> {
        let addresses: Vec<_> = self.steps.iter().filter_map(|work| work.wanted().address()).collect();
        self.choice.conditions().check(&addresses)
    }
}

/// One file that changes, alone or as one of several.
#[derive(Clone, Copy)]
pub(super) struct Changing<'file> {
    pub(super) call: &'file Call,
    pub(super) source: &'file Source,
    pub(super) tree: &'file Tree<'file>,
    pub(super) request: &'file Request,
    pub(super) is_one_of_several: bool,
}

/// One line in the list of changes in many files.
pub(super) struct ChangedValue {
    /// Counted from 0.
    pub(super) document: usize,
    /// Its line in the old text, or in the new one if it is new. See [`line_in_list`](crate::places::line_in_list).
    pub(super) line: String,
    /// Its line in the text after all changes, `None` if it is gone.
    pub(super) line_after: Option<String>,
    pub(super) path: Path,
    /// The same with the number of a new item, for JSON.
    pub(super) place: Path,
    pub(super) old: Option<String>,
    pub(super) new: Option<String>,
    /// The new name of its key.
    pub(super) name: Option<String>,
    /// The new path of a renamed or moved entry.
    pub(super) to: Option<Path>,
}

impl ChangedValue {
    pub(super) fn is_removed(&self) -> bool {
        self.old.is_some() && self.new.is_none()
    }
}

/// Changes one file, or all files of a folder or a pattern.
pub(super) fn change(call: &Call, word: &str, request: &Request) -> Result<Answer> {
    request.check_conditions()?;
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
    let (source, after) = Source::work_on(call, name, |source| {
        request.check_language(source)?;
        let tree = source.any_tree()?;
        let changing = Changing {
            call,
            source,
            tree: &tree,
            request,
            is_one_of_several: false,
        };
        changing.change().or_else(|failure| {
            let mut again = Again::new(request);
            again.look(&tree);
            again.explain(source.shown_name(), failure)?;
            changing.leave()
        })
    })?;
    finish(call, &source, after, request.is_trial)
}

/// The new text of one file for the modules. The request is a trial, so nothing is written or listed.
pub(super) fn change_text(call: &Call, source: &Source, tree: &Tree, request: &Request) -> Result<After> {
    let changing = Changing {
        call,
        source,
        tree,
        request,
        is_one_of_several: false,
    };
    changing.change()
}

/// The whole new text of a file, before it is saved.
pub(super) struct After {
    pub(super) text: String,
    pub(super) changes: Vec<Change>,
    pub(super) notes: Vec<Note>,
    /// For `--format json`.
    pub(super) report: Option<Report>,
    /// True if the changed lines can have passwords in them.
    pub(super) hides_values: bool,
    /// What `--dry-run` lists then.
    pub(super) names: String,
    /// The comments at changed places that ask for care.
    pub(super) warnings: Vec<OwnComment>,
}

impl After {
    pub(super) fn new(source: &Source, tree: &Tree, changed: Changed) -> Result<After> {
        Ok(After {
            warnings: warnings_of(tree, &changed),
            text: source.with_yaml(&changed.text)?,
            changes: changed.changes,
            notes: plain_notes(tree, changed.notes),
            report: None,
            hides_values: tree.hides_values(),
            names: String::new(),
        })
    }
}

/// Saves the new text, prints it for standard input, or only shows what would change.
pub(super) fn finish(call: &Call, source: &Source, mut after: After, is_trial: bool) -> Result<Answer> {
    say_notes(source.shown_name(), &after.notes);
    say_warnings([(source.shown_name(), after.warnings.as_slice(), after.hides_values)]);
    // a text that comes through a pipe is a copy
    if source.name != STANDARD_INPUT && after.text != source.text && is_generated(&source.text) {
        say_generated(&[source.shown_name().to_string()]);
    }
    let unknown = || {
        let texts = (source.text.as_str(), after.text.as_str());
        NewKeys::default().look(Some(&from_disk(call)), &source.name, texts, &after.changes)
    };
    let save = if after.hides_values { save_unseen } else { save };
    if after.report.is_some() {
        if !is_trial {
            save(&source.name, &source.text, &after.text)?;
        }
        let unknown = unknown();
        let mut report = after.report.take().unwrap_or_default();
        report.add_unknown(&unknown);
        report.print(!is_trial && after.text != source.text)?;
        new_keys::say(&unknown);
        return Ok(Answer::Fine);
    }
    if is_trial && after.hides_values {
        print_bytes(after.names.as_bytes())?;
        say("dry run, nothing was written");
    } else if is_trial {
        Changes::new(&source.text, &after.text).print(source.shown_name())?;
    } else if source.name == STANDARD_INPUT {
        print_text(&after.text)?;
    } else {
        save(&source.name, &source.text, &after.text)?;
    }
    new_keys::say(&unknown());
    Ok(Answer::Fine)
}

/// The second parser reads no templates, so its own reason would only confuse.
fn plain_notes(tree: &Tree, mut notes: Vec<Note>) -> Vec<Note> {
    for note in notes
        .iter_mut()
        .filter(|note| tree.is_template() && note.message.starts_with("the second parser "))
    {
        note.message = "this is a template, so only one of the two parsers could check the change".into();
    }
    notes
}

impl Changing<'_> {
    pub(super) fn hides_values(&self) -> bool {
        self.tree.hides_values() || self.request.is_secret
    }

    /// Changes the only file of this call.
    fn change(&self) -> Result<After> {
        let Changing {
            call,
            source,
            tree,
            request,
            ..
        } = *self;
        let mut count = Count::new(request);
        let choice = &request.choice;
        let is_for_several = choice.conditions().has_without()
            || tree.documents().len() > 1 && (choice.has_conditions() || choice.has_all());
        // nobody has typed the path that belongs to a line
        let is_line = request.steps.iter().any(|work| work.wanted().address().is_none());
        let has_list = request.has_json || self.hides_values();
        if !request.has_star() && !is_for_several && !is_line && !has_list && !request.has_tag() {
            self.look_at_conditions(&mut count)?;
            let changed = self.apply()?;
            count.say_idle(request, source.shown_name());
            return After::new(source, tree, changed);
        }
        let change = self.prepare(&mut count)?;
        Failure::all(count.failures(call, request, (&source.name, None)))?;
        count.check_images(call, request, &source.name)?;
        count.say_idle(request, source.shown_name());
        count.say_lacking_in_file(request, source.shown_name());
        let Some(mut change) = change else {
            count.say_left_out(request, source.shown_name());
            let notes = plain_notes(tree, count.notes);
            return Ok(After { notes, ..self.leave()? });
        };
        if request.has_json {
            let mut report = Report::default();
            report.add(&change, request.is_trial);
            change.after.report = Some(report);
        } else if !request.is_trial {
            many::say_changes(std::slice::from_ref(&change));
        } else if change.hides_values {
            change.after.names = many::names(std::slice::from_ref(&change));
        }
        change.after.hides_values = change.hides_values;
        Ok(change.after)
    }

    /// Nothing changes. Standard input is still printed.
    fn leave(&self) -> Result<After> {
        let same = Editor::new(self.tree).and_then(Editor::finish).map_err(Failure::from)?;
        Ok(After {
            report: self.request.has_json.then(Report::default),
            ..After::new(self.source, self.tree, same)?
        })
    }

    /// A password in place of a whole map is a mistake.
    pub(super) fn check_secret(&self, tree: &Tree, document: usize, path: &Path) -> Result<()> {
        let Ok(found) = tree.find(document, path) else {
            return Ok(());
        };
        if !self.request.is_secret || tree.children(found.value).next().is_none() {
            return Ok(());
        }
        let what = if tree.node(found.value).kind == Kind::Map {
            "a map"
        } else {
            "a list"
        };
        let message = format!(
            "{} is {what}, and the new value would replace all of it",
            path_or_file(path)
        );
        let failure = Failure::new(message).in_file(self.source.shown_name());
        Err(failure.tip("name a value in it, or delete it first"))
    }

    fn apply(&self) -> Result<Changed> {
        let Changing {
            call,
            source,
            tree,
            request,
            ..
        } = *self;
        let in_file = |problem: Problem| Failure::from(problem).in_file(source.shown_name());
        let mut editor = Editor::new(tree).map_err(in_file)?;
        let mut deleted = Deleted::default();
        let mut sorted = Vec::new();
        for (number, step) in request.steps.iter().enumerate() {
            match step {
                Work::Set { wanted, value, .. } => {
                    // an earlier step may have added the place of this one
                    let text = editor.text().to_string();
                    let again = (number > 0).then(|| tree.read_again(&text));
                    let now = again.as_ref().unwrap_or(tree);
                    let creates = step.creates(request);
                    let found = request.choice.several(call, source, (now, tree), wanted, creates)?;
                    deleted.check_new(source.shown_name(), &found)?;
                    let options = self.options_for(&found, value);
                    for (document, path) in &found {
                        check_value(call, source, now, (*document, path), wanted, value, options)?;
                        self.check_secret(now, *document, path)?;
                    }
                    say_typed_break(source, now, &found, value, options);
                    let result = editor.set_in_documents(&found, value, options).map(drop);
                    result.map_err(|place| self.cannot_set(now, step, &found, place))?;
                }
                // a new tag goes through `prepare`
                Work::Tag { .. } => {}
                // paths to delete belong to the old text
                Work::Delete { wanted } => {
                    let found = request.choice.several(call, source, (tree, tree), wanted, false)?;
                    for (document, path) in found {
                        deleted
                            .add(tree, document, path, wanted)
                            .map_err(|problem| request.choice.explain(call, source, tree, wanted, problem))?;
                    }
                }
                Work::Rename { wanted, name } => {
                    let found = request.choice.several(call, source, (tree, tree), wanted, false)?;
                    self.rename(wanted, &found, name, &mut editor)?;
                }
                Work::Move { wanted, to } => {
                    let found = request.choice.several(call, source, (tree, tree), wanted, false)?;
                    self.move_entries(wanted, &found, to, &mut editor)?;
                }
                Work::Sort { wanted, .. } => {
                    sorted.extend(request.choice.several(call, source, (tree, tree), wanted, false)?);
                }
            }
        }
        self.sort(&sorted, &mut editor)?;
        deleted.delete(&mut editor, tree, request.has_star()).map_err(in_file)?;
        editor.keep_aliases();
        let mut changed = editor.finish().map_err(in_file)?;
        let elsewhere = changed
            .changes
            .iter()
            .filter_map(|change| already_there(tree, change, request.options.creates_path));
        let elsewhere: Vec<Note> = elsewhere.collect();
        changed.notes.extend(elsewhere);
        if tree.is_toml() {
            changed
                .notes
                .extend(self.packages_twice(&tree.read_again(&changed.text), &changed.changes));
        }
        changed.notes.extend(deleted.still_there(tree, &changed.text));
        Ok(changed)
    }

    /// Two items about one package are allowed, with different markers, but often only one is meant.
    pub(super) fn packages_twice(&self, after: &Tree, changes: &[Change]) -> Vec<Note> {
        let command = |name: &str, path: &Path| {
            let words = [&self.source.name, &path.to_string()].map(|word| shell_word(word));
            format!("{PROGRAM} {name} {}", words.join(" "))
        };
        let note = |change: &Change| {
            let same = self.tree.same_package(after, change)?;
            let (list, _) = same.old.split_last()?;
            let set = format!("{} {}", command("set", &same.old), shell_word(&same.text));
            let undo = match self.request.is_trial {
                true => String::new(),
                false => format!(", and {} removes the new one", command("delete", &same.new)),
            };
            let message = format!("{list} has {} already, {set} changes that one{undo}", same.name);
            Some(Note::new(message).at(same.place))
        };
        changes.iter().filter_map(note).collect()
    }

    /// The paths of all steps belong to the text before the call, so all of them are sorted together.
    pub(super) fn sort(&self, places: &[(usize, Path)], editor: &mut Editor) -> Result<()> {
        let Some(Work::Sort { wanted, options }) = self.request.steps.first() else {
            return Ok(());
        };
        editor.sort(places, options).map(drop).map_err(|(document, problem)| {
            let tip = match problem.code {
                "list-of-values" => format!("{} sorts it", self.call.with("--values")),
                "list-of-maps" => {
                    let keys = problem.message.split_once(" have ").map_or("", |(_, keys)| keys);
                    let keys: Vec<&str> = keys.split(", ").filter(|key| !key.is_empty()).collect();
                    let key = keys.iter().find(|key| **key == "name").or(keys.first());
                    let with_key = |key: &&str| self.call.with(&format!("--by {}", shell_word(key)));
                    key.map(with_key).unwrap_or_default()
                }
                _ => String::new(),
            };
            self.explained(wanted, places, (document, problem)).tip(tip)
        })
    }

    /// Names the document if several of them would change.
    fn explained(
        &self,
        wanted: &Wanted,
        places: &[(usize, Path)],
        (document, mut problem): (usize, Problem),
    ) -> Failure {
        let is_path = matches!(wanted, Wanted::Path { .. });
        if is_path && places.iter().any(|(other, _)| *other != document) && problem.place.is_none() {
            problem.message = format!("document {}: {}", document + 1, problem.message);
        }
        self.request
            .choice
            .explain(self.call, self.source, self.tree, wanted, problem)
    }

    /// Each entry stays in its document. Returns the new paths.
    pub(super) fn move_entries(
        &self,
        wanted: &Wanted,
        places: &[(usize, Path)],
        to: &Address,
        editor: &mut Editor,
    ) -> Result<Vec<Path>> {
        let from = wanted.address().cloned().unwrap_or_default();
        let moves = places.iter().map(|(document, path)| {
            let to = to.with_entries_of(&from, path);
            let place = self.tree.locate(*document, &to).or_else(|problem| {
                // such as an item that is not there
                Path::from_str(&to.to_string()).map_err(|_| problem)
            });
            place
                .map(|to| (*document, path.clone(), to))
                .map_err(|problem| self.explained(wanted, places, (*document, problem)))
        });
        let moves: Vec<(usize, Path, Path)> = moves.collect::<Result<_>>()?;
        let new_key = |(_, path, to): &(usize, Path, Path)| {
            let ((around, _), (there, key)) = (path.split_last()?, to.split_last()?);
            key.as_key().filter(|_| around == there).map(str::to_string)
        };
        let mut keys: Vec<Option<String>> = moves.iter().map(new_key).collect();
        keys.dedup();
        // all at once, so that no note says that the next one keeps its name
        if let ([Some(name)], true) = (keys.as_slice(), places.len() > 1) {
            self.rename(wanted, places, name, editor)?;
        } else {
            let moved = editor.move_in_documents(&moves).map(drop);
            moved.map_err(|problem| self.explained(wanted, places, problem))?;
        }
        Ok(moves.into_iter().map(|(_, _, to)| to).collect())
    }

    /// Only the key on the line of `FILE:LINE`, also if its map has it twice.
    pub(super) fn rename(
        &self,
        wanted: &Wanted,
        places: &[(usize, Path)],
        name: &str,
        editor: &mut Editor,
    ) -> Result<()> {
        let result = match wanted {
            Wanted::Line { line, column, .. } if !places.is_empty() => {
                let renamed = editor.rename_on_line(*line, *column, name).map(drop);
                renamed.map_err(|problem| (0, problem))
            }
            _ => editor.rename(places, name).map(drop),
        };
        result.map_err(|problem| self.explained(wanted, places, problem))
    }

    /// Why a value could not be written in one of the places.
    pub(super) fn cannot_set(
        &self,
        now: &Tree,
        work: &Work,
        places: &[(usize, Path)],
        (document, problem): (usize, Problem),
    ) -> Failure {
        let Changing {
            call, source, request, ..
        } = *self;
        let (wanted, value) = match work {
            Work::Set { wanted, value, .. } => (wanted, value.as_str()),
            work => (work.wanted(), ""),
        };
        if let Some(failure) = broken_value(call, source, request, value, &problem) {
            return failure;
        }
        let mut problem = about_value(call, request, value, problem);
        if problem.code == "missing-steps" {
            let is_star = matches!(wanted, Wanted::Path { address, .. } if misses_star(now, document, address));
            let reason = problem.message.split_once(". The rest");
            let reason = reason.map_or(problem.message.as_str(), |(reason, _)| reason);
            let all = if now.is_settings() { "it" } else { "all of it" };
            problem = Problem {
                code: "no-such-key",
                message: if is_star {
                    reason.to_string()
                } else {
                    format!("{}, --create adds {all}", problem.message)
                },
                place: None,
                hint: String::new(),
            };
        } else if places.iter().any(|(other, _)| *other != document) {
            problem.message = format!("document {}: {}", document + 1, problem.message);
        }
        let tip = (problem.code == "through-alias")
            .then(|| own_value_tip(source, now, places, (document, &problem)))
            .flatten();
        let failure = request.choice.explain(call, source, now, wanted, problem);
        failure.tip(tip.unwrap_or_default())
    }
}

fn path_or_file(path: &Path) -> String {
    if path.is_empty() {
        "the whole file".into()
    } else {
        path.to_string()
    }
}

/// The command that opens the only map which should get another value than the one from its merge key.
fn own_value_tip(
    source: &Source,
    tree: &Tree,
    places: &[(usize, Path)],
    (document, problem): (usize, &Problem),
) -> Option<String> {
    let number = format!("document {}: ", document + 1);
    let message = problem.message.strip_prefix(&number).unwrap_or(&problem.message);
    let (document, path) = places
        .iter()
        .find(|(other, path)| *other == document && message.starts_with(&format!("{path} comes from ")))?;
    let (mut map, _) = path.split_last()?;
    while tree.find(*document, &map).ok()?.alias.is_some() {
        map = map.split_last()?.0;
    }
    let value = tree.find(*document, &map).ok()?.value;
    if tree.node(value).kind != Kind::Map || source.name == STANDARD_INPUT || map.is_empty() {
        return None;
    }
    let words = [&source.name, &map.to_string()].map(|word| shell_word(word)).join(" ");
    let command = in_document(format!("{PROGRAM} edit {words}"), tree, *document);
    Some(format!("{command} opens {map}, for a value only there"))
}

/// Names the deleted keys that still have a value, because `<<` brings it from another map.
pub(super) fn still_there<'path>(tree: &Tree, deleted: impl Iterator<Item = &'path (usize, Path)>) -> Option<Note> {
    const MOST_SHOWN: usize = 3;
    let has_documents = tree.documents().len() > 1;
    let still = |(document, path): &(usize, Path)| {
        let alias = tree.find(*document, path).ok()?.alias?;
        let name = if has_documents {
            format!("{path} in document {}", document + 1)
        } else {
            path.to_string()
        };
        Some((name, alias))
    };
    let (names, aliases): (Vec<_>, Vec<_>) = deleted.filter_map(still).unzip();
    let why = match aliases.as_slice() {
        [] => return None,
        [alias] if tree.node(*alias).kind == Kind::Alias => {
            format!("is still there, because << takes it from &{}", tree.alias(*alias))
        }
        [_] => "is still there, because << brings it".into(),
        _ => "are still there, because << brings them".into(),
    };
    Some(Note::new(format!("{} {why}", some_of(&names, MOST_SHOWN))))
}

/// Where a value starts, the length of its path, and the value.
type Position = (u32, usize, NodeId);

/// The places to delete, each one once however its path is written.
#[derive(Default)]
pub(super) struct Deleted {
    places: BTreeMap<Reverse<Position>, (usize, Path)>,
    /// True if a list item goes, because then the numbers of the others change.
    has_items: bool,
    /// The line and the column of one of two equal keys, which no path can name.
    double: Option<(usize, Option<usize>)>,
}

impl Deleted {
    /// False if the place is there already.
    pub(super) fn add(
        &mut self,
        tree: &Tree,
        document: usize,
        path: Path,
        wanted: &Wanted,
    ) -> confq_core::Result<bool> {
        let found = match (tree.find(document, &path), wanted) {
            (Err(problem), Wanted::Line { line, column, .. })
                if problem.code == "double-key" && !tree.is_template() =>
            {
                self.double = Some((*line, *column));
                return Ok(true);
            }
            (found, _) => found?,
        };
        let start = tree.node(found.alias.unwrap_or(found.value)).span.start;
        let place = Reverse((start, path.steps().len(), found.value));
        self.has_items |= found.key.is_none();
        Ok(self.places.insert(place, (document, path)).is_none())
    }

    /// Everything is deleted at the end, so a new value at the same place would be lost.
    pub(super) fn check_new(&self, file: &str, places: &[(usize, Path)]) -> Result<()> {
        let is_there = |(document, path): &&(usize, Path)| {
            let mut deleted = self.places.values().filter(|(other, _)| other == document);
            let new = path.steps();
            deleted.any(|(_, old)| new.starts_with(old.steps()) || old.steps().starts_with(new))
        };
        let Some((_, path)) = places.iter().find(is_there) else {
            return Ok(());
        };
        let message = format!("{path} is set, and a step before deletes something there");
        let tip = "set replaces the old value, so leave out the deletion, or delete it in a call of its own";
        Err(Failure::new(message).in_file(file).tip(tip))
    }

    pub(super) fn still_there(&self, before: &Tree, after: &str) -> Vec<Note> {
        let places = || self.places.values().rev();
        let has_merge = !self.has_items && !self.places.is_empty() && after.contains("<<");
        let merged = has_merge.then(|| still_there(&before.read_again(after), places()));
        merged
            .flatten()
            .into_iter()
            .chain(still_named(before, after, places()))
            .collect()
    }

    /// The order can decide which comments stay, so the other one is tried if a comment gets lost.
    pub(super) fn delete(&self, editor: &mut Editor, tree: &Tree, has_star: bool) -> confq_core::Result<()> {
        if let Some((line, column)) = self.double {
            // no number of a list item changes, because this is an entry of a map
            editor.delete_on_line(line, column)?;
        }
        let delete = |rounds: &[Vec<(usize, Path)>]| {
            let mut editor = editor.clone();
            for places in rounds {
                editor.delete_in_documents(places).map_err(|(_, problem)| problem)?;
            }
            Ok(editor)
        };
        let (from_end, rounds) = (vec![self.in_one_round()], self.in_rounds());
        let (first, second) = if has_star || tree.is_toml() {
            // thousands of entries in rounds of their own would take minutes
            (from_end, vec![rounds.concat()])
        } else if tree.is_hcl() {
            // a comment beside two entries only stays if both go at once
            (vec![rounds.concat()], from_end)
        } else {
            (rounds, from_end)
        };
        *editor = match delete(&first) {
            Ok(done) if done.has_lost_comment() => {
                let other = delete(&second).ok().filter(|other| !other.has_lost_comment());
                other.unwrap_or(done)
            }
            Ok(done) => done,
            Err(problem) => delete(&second).map_err(|_| problem)?,
        };
        Ok(())
    }

    /// The numbers of the other list items stay right, and no entry becomes the first one too early.
    fn in_one_round(&self) -> Vec<(usize, Path)> {
        self.places.values().cloned().collect()
    }

    /// In rounds with one place of each document.
    fn in_rounds(&self) -> Vec<Vec<(usize, Path)>> {
        let mut documents: BTreeMap<usize, Vec<Path>> = BTreeMap::new();
        for (document, path) in self.places.values() {
            documents.entry(*document).or_default().push(path.clone());
        }
        let mut rounds: Vec<Vec<(usize, Path)>> = Vec::new();
        for (document, paths) in documents.into_iter().rev() {
            for (number, path) in delete_order(&paths).into_iter().enumerate() {
                match rounds.get_mut(number) {
                    Some(round) => round.push((document, path)),
                    None => rounds.push(vec![(document, path)]),
                }
            }
        }
        rounds
    }
}

/// Whoever adds a key can mean the same one deeper in the file, or one with another end beside it.
pub(super) fn already_there(tree: &Tree, change: &Change, is_wanted: bool) -> Option<Note> {
    let Action::Add(_) = &change.action else { return None };
    let (path, new) = (&change.path, change.path.steps());
    let deeper = match tree.find(change.document, &Path::from_iter(new.first().cloned())) {
        Ok(_) => None,
        Err(_) => paths(tree, change.document, path)
            .into_iter()
            .find(|path| path.steps().ends_with(new)),
    };
    let beside = || {
        let key = close_key(tree, change.document, path).filter(|_| !is_wanted)?;
        Some(path.split_last()?.0.join(Step::Key(key)))
    };
    Some(there_is(&deeper.or_else(beside)?.to_string()))
}

pub(super) fn there_is(path: &str) -> Note {
    Note::new(format!("there is {path} already"))
}

/// The failure if the new value itself is broken, and not the file.
pub(super) fn broken_value(
    call: &Call,
    source: &Source,
    request: &Request,
    value: &str,
    problem: &Problem,
) -> Option<Failure> {
    let tree = parse(value);
    let first = tree.problems().first()?;
    if !problem.message.ends_with(first.message.as_str()) {
        return None;
    }
    let is_json = language_of(&source.name).json() == confq_core::Json::Expected;
    let reason = if is_json { "" } else { "this is not valid YAML: " };
    let message = format!("the new value: {reason}{first}");
    let cause = Cause::of("broken-value");
    let failure = Failure::new(message).in_file(source.shown_name()).because(cause);
    if value.contains(['\n', '\r']) {
        let is_open = request.options.read_as == ReadAs::LikeBefore;
        let as_text = if is_open {
            "--text writes it as a text with all its lines"
        } else {
            ""
        };
        return Some(failure.tip(&first.hint).tip(as_text));
    }
    let can_only_be_text = value.trim_start().starts_with(['@', '`', '%']);
    let hint = if can_only_be_text { "" } else { &first.hint };
    Some(failure.tip(hint).tip(as_text(call, request, value)))
}

/// Quotes alone do not help, because the shell removes them.
fn as_text(call: &Call, request: &Request, value: &str) -> String {
    let what = if value.is_empty() {
        "an empty text"
    } else {
        "it as a text"
    };
    if request.steps.len() == 1 && request.options.read_as == ReadAs::LikeBefore {
        example(format!("{} writes {what}", call.with("--text")))
    } else {
        format!("{} writes {what}", shell_word(&json::string(value)))
    }
}

/// An empty value, or `*.txt` alone, is often meant as a text.
pub(super) fn about_value(call: &Call, request: &Request, value: &str, problem: Problem) -> Problem {
    let is_unknown = problem.code == "unknown-alias" && problem.hint.contains("in quotes");
    let tree = parse(value);
    let root = tree.documents().first().and_then(|document| document.root);
    let is_alias = root.is_some_and(|root| tree.node(root).kind == Kind::Alias);
    let rest = match problem.code {
        "empty-value" if value.trim().is_empty() => ", null with --yaml writes no value",
        "empty-value" => "",
        _ if is_unknown && is_alias => ", otherwise check the name",
        _ => return problem,
    };
    Problem {
        hint: example(as_text(call, request, value) + rest),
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
            check_action(call, source, tree, (document, path), found.value, options.read_as)?;
            check_package(call, source, tree, path, found.value, (wanted, value, options.read_as))?;
            if options.read_as == ReadAs::LikeBefore && !path.is_empty() {
                check_collection(call, source, tree, (document, path), found.value, (wanted, value))?;
            }
            Ok(())
        }
        Err(problem) if problem.is_missing() && !options.creates_path => {
            let checked = check_new_key(call, source, tree, (document, path), wanted);
            checked.map_err(|failure| failure.because(&problem))
        }
        Err(_) => Ok(()),
    }
}

/// In normal quotes, a shell leaves `\\n` as it is.
pub(super) fn say_typed_break(
    source: &Source,
    tree: &Tree,
    places: &[(usize, Path)],
    value: &str,
    options: SetOptions,
) {
    let has_lines = |(document, path): &(usize, Path)| {
        let found = tree.find(*document, path).and_then(|found| tree.resolve(found.value));
        found.is_ok_and(|value| tree.node(value).kind == Kind::Scalar && tree.value(value).contains('\n'))
    };
    let is_typed = options.read_as != ReadAs::Yaml && value.contains("\\n") && !value.contains('\n');
    if is_typed && places.iter().any(has_lines) {
        let message = "\\n stays two characters here, and in bash and zsh $'...' makes line breaks of it";
        say_note(format!("{}: {message}", source.shown_name()));
    }
}

fn check_action(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    old: NodeId,
    read_as: ReadAs,
) -> Result<()> {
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
        shown_action(action)
    );
    let name = source.shown_name();
    let cause = Cause {
        code: "template-action",
        line: Some(line),
        is_missing: false,
    };
    let failure = Failure::new(message).in_file(name).because(cause);
    if is_go {
        return Err(failure.tip("change the template itself"));
    }
    let words = [&source.name, &path.to_string(), action].map(shell_word).join(" ");
    let command = in_document(format!("{PROGRAM} set {words} --text"), tree, document);
    let other = if is_helm_action(action) {
        "change the template itself".to_string()
    } else if action.contains(['"', '\'', '`']) {
        // a text in it could be a password
        String::new()
    } else {
        format!("{command} puts it in quotes")
    };
    Err(failure
        .tip(other)
        .tip(example(format!("{} replaces it", call.with("--yaml")))))
}

/// Whoever finds an item by the name of its package means the same package.
fn check_package(
    call: &Call,
    source: &Source,
    tree: &Tree,
    path: &Path,
    old: NodeId,
    (wanted, value, read_as): (&Wanted, &str, ReadAs),
) -> Result<()> {
    let Wanted::Path { typed, address } = wanted else {
        return Ok(());
    };
    let Some(lost) = tree.lost_package(address, old, value, read_as) else {
        return Ok(());
    };
    let is_for_several = address.count_stars() > 0 || call.file().is_some_and(|file| is_several(&file));
    let tip = match &lost.meant {
        // another place can have other extras
        Some(whole) if is_for_several => example(call.did_you_mean(value, whole)),
        Some(whole) => call.did_you_mean(value, whole),
        None if lost.is_other => {
            let number = call.corrected(typed, &path.to_string());
            example(format!("{number} puts another package in its place"))
        }
        None => format!(
            "write the whole text, such as {}",
            shell_word(&format!("{}>=2.0", lost.name))
        ),
    };
    let message = format!(
        "{path} is about {}, and the new text does not start with this name",
        lost.name
    );
    let problem = Problem::new("other-package", message, "").at(tree.place(tree.node(old).span.start));
    Err(Failure::from(problem).in_file(source.shown_name()).tip(tip))
}

fn check_collection(
    call: &Call,
    source: &Source,
    tree: &Tree,
    (document, path): (usize, &Path),
    old: NodeId,
    (wanted, value): (&Wanted, &str),
) -> Result<()> {
    let (what, count) = match tree.node(old).kind {
        Kind::Map => ("a map", plural(tree.entries(old).count(), "key")),
        Kind::List => ("a list", plural(tree.children(old).count(), "item")),
        Kind::Scalar | Kind::Alias => return Ok(()),
    };
    let is_other = tree.is_toml() || tree.is_hcl() || tree.is_settings();
    let is_text = !is_other && is_text_with_lines(value);
    if tree.children(old).next().is_none() || !is_single(value) && !is_text {
        return Ok(());
    }
    let shown = match tree.hides_values() {
        true => "the new value".to_string(),
        false => one_line(value, 30),
    };
    let message = format!("{path} is {what} with {count}, and {shown} would replace all of it");
    let tip = if wanted.address().is_some_and(|address| address.count_stars() > 0) {
        leave_out(call, tree, &Address::default(), &[], &(document, path.clone()))
    } else if let Some(version) = version_in(tree, old, path) {
        let words = [&source.name, &version.to_string(), value].map(shell_word).join(" ");
        format!("{PROGRAM} set {words} changes only its version")
    } else if tree.is_settings() && tree.node(old).kind == Kind::List {
        let (first, new) = (path.join(Step::Index(0)), path.join(Step::NewItem));
        format!("{first} is the first one, and {new} a new one")
    } else if is_other && tree.node(old).style == Style::Block {
        "name a key in it, or delete it first".to_string()
    } else {
        let flag = if is_text { "--text" } else { "--yaml" };
        example(format!("{} replaces it", call.with(flag)))
    };
    Err(Failure::new(message).in_file(source.shown_name()).tip(tip))
}

/// `dependencies.serde.version` for a package that is a table in TOML.
fn version_in(tree: &Tree, package: NodeId, path: &Path) -> Option<Path> {
    let is_package = is_package_in_toml(path) && tree.is_toml();
    let mut keys = tree.entries(package).map(|(key, _)| tree.value(key));
    (is_package && keys.any(|key| key == "version")).then(|| path.join(Step::Key("version".into())))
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
    let create_adds_it = if adds_keys(call) {
        "--create adds it as a new key"
    } else {
        ""
    };
    let is_meant = |meant: &Address| meant.count_stars() == 0 && has_entries(tree, document, meant);
    if let Some(meant) = from_other_tools(typed).filter(is_meant) {
        return Err(
            Failure::new(format!("there is no key {path}, but there is something at {meant}"))
                .in_file(name)
                .tip(call.did_you_mean(typed, &meant.to_string()))
                .tip(create_adds_it),
        );
    }
    let Some((similar, key)) = similar_key(tree, document, path) else {
        return Ok(());
    };
    let right = path
        .split_last()
        .map(|(around, _)| around.join(Step::Key(similar.clone())));
    let right = right.map(|path| path.to_string()).unwrap_or_default();
    let key = Path::from_iter([Step::Key(key)]);
    let message = format!("there is no key {key}, and it looks like a typo of {similar}");
    Err(Failure::new(message)
        .in_file(name)
        .tip(call.did_you_mean(typed, &right))
        .tip(create_adds_it))
}

/// The existing key that was probably meant, and the new one.
pub(super) fn similar_key(tree: &Tree, document: usize, path: &Path) -> Option<(String, String)> {
    let (key, keys) = keys_beside(tree, document, path)?;
    let similar = typing_mistake(&key, keys.iter().map(String::as_str))?;
    Some((similar.to_string(), key))
}

/// Like [`similar_key`], but also with one letter more or less at the end. That can be right, such as `port` next to `ports`.
pub(super) fn close_key(tree: &Tree, document: usize, path: &Path) -> Option<String> {
    let (key, keys) = keys_beside(tree, document, path)?;
    let known: Vec<&str> = keys.iter().map(String::as_str).collect();
    slip(&key, &known).map(str::to_string)
}

/// The last key of a path, and the keys of the map in which it is or would be.
fn keys_beside(tree: &Tree, document: usize, path: &Path) -> Option<(String, Vec<String>)> {
    let (around, last) = path.split_last()?;
    let key = last.as_key()?;
    let map = tree
        .find(document, &around)
        .and_then(|found| tree.resolve(found.value))
        .ok()?;
    let keys = tree
        .entries(map)
        .filter(|(key, _)| tree.node(*key).kind == Kind::Scalar);
    Some((
        key.to_string(),
        keys.map(|(key, _)| tree.value(key).into_owned()).collect(),
    ))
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
