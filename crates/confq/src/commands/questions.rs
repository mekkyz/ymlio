//! Questions with several answers, for `get` and `paths`: from one file, or from all files of a folder or a pattern.

use super::many::{is_several, say_templates, say_without_yaml};
use crate::command_line::{Call, shell_word};
use crate::conditions::EmptyKeys;
use crate::failure::{Answer, Failure, Result};
use crate::input::{Source, shown_name};
use crate::language::{flag_for, is_markdown_name};
use crate::output::{plural, say_note};
use crate::places::{Choice, Named, Places, Wanted};
use crate::search::{find_yaml_to_show, no_yaml_in};
use crate::spelling::{Spelling, no_language};
use confq_core::program::PROGRAM;
use confq_core::suggest::needs_language;
use confq_core::{Address, Found, Match, Path, Problem, Tree};

pub(super) struct Question<'call> {
    call: &'call Call,
    /// A file, a folder or a pattern.
    word: String,
    wanted: Wanted,
    pub(super) address: Address,
    choice: Choice,
    pub(super) is_folder: bool,
    /// Only the YAML at the top of a Markdown file is read.
    has_only_top: bool,
}

/// A value that was found.
pub(super) struct Answered {
    pub(super) document: usize,
    pub(super) path: Path,
    pub(super) found: Found,
}

/// What one file answers.
pub(super) struct Answers<'file> {
    pub(super) name: &'file str,
    pub(super) tree: &'file Tree<'file>,
    pub(super) found: Vec<Answered>,
}

/// What is left to say after the answers are printed.
pub(super) struct Rest {
    templates: Vec<String>,
    without_yaml: Vec<String>,
    notes: Vec<String>,
    failures: Vec<Failure>,
}

impl<'call> Question<'call> {
    /// `None` if the command is about one value of one file.
    pub(super) fn of(call: &'call Call, named: &Named, needs_path: bool) -> Result<Option<Question<'call>>> {
        let choice = Choice::of_questions(call)?;
        if named.line.is_some() {
            if choice.has_conditions() {
                let message = "a line is one value already, so --where and --without need a path";
                return Err(Failure::wrong_use(message));
            }
            return Ok(None);
        }
        let is_folder = is_several(&named.file);
        let typed = match call.value("path") {
            Some(typed) => typed,
            None if !needs_path => String::new(),
            None if is_folder => return Err(Failure::wrong_use("PATH is missing")),
            None => return Ok(None),
        };
        let wanted = Wanted::path(call, &typed)?;
        let Wanted::Path { address, .. } = &wanted else {
            return Ok(None);
        };
        if !is_folder && !choice.has_conditions() && address.count_stars() == 0 {
            return Ok(None);
        }
        if is_folder && choice.has_document() {
            return Err(choice.no_document_of_several(call));
        }
        choice.conditions().check(&[address])?;
        Ok(Some(Question {
            call,
            word: named.file.clone(),
            address: address.clone(),
            wanted,
            choice,
            is_folder,
            has_only_top: false,
        }))
    }

    /// Like [`Source::work_on`]. `print` must not write to standard output before an error.
    pub(super) fn answer(mut self, print: impl Fn(&Question) -> Result<Answer>) -> Result<Answer> {
        match print(&self) {
            Err(failure) if !self.is_folder && is_markdown_name(&self.word) => {
                Source::read(self.call, &self.word)?.only_top_after(failure)?;
                self.has_only_top = true;
                print(&self)
            }
            answer => answer,
        }
    }

    /// The same question for another command.
    pub(super) fn with_command(&self, command: &str) -> String {
        let conditions = self.choice.conditions().iter().map(|condition| condition.as_words());
        let words = [shell_word(&self.word), shell_word(&self.address.to_string())];
        let words = words.into_iter().chain(conditions).chain(flag_for(&self.word));
        format!("{PROGRAM} {command} {}", words.collect::<Vec<_>>().join(" "))
    }

    /// Passes on what each file answers. A failure of `show` stops everything.
    pub(super) fn ask(&self, mut show: impl FnMut(&Answers) -> Result<()>) -> Result<Rest> {
        let mut rest = Rest {
            templates: Vec::new(),
            without_yaml: Vec::new(),
            notes: Vec::new(),
            failures: Vec::new(),
        };
        let files: Vec<String> = if self.is_folder {
            let found = find_yaml_to_show(self.call, &self.word, &mut rest.failures);
            found.into_iter().map(|file| file.place).collect()
        } else {
            vec![self.word.clone()]
        };
        if files.is_empty() && rest.failures.is_empty() {
            return Err(no_yaml_in(self.call, &self.word));
        }
        let typed = match &self.wanted {
            Wanted::Path { typed, .. } | Wanted::Line { typed, .. } => typed,
        };
        let mut path = Spelling::of_path(typed, &self.address);
        let conditions = self.choice.conditions().iter();
        let mut conditions: Vec<_> = conditions
            .map(|condition| Spelling::of_condition(condition, &self.address))
            .collect();
        let (mut looked_at, mut files_looked_at) = (0, 0);
        let (mut empty, mut lacking) = (EmptyKeys::default(), 0);
        let (mut has_start, mut has_answer) = (false, false);
        for name in &files {
            let read = if self.is_folder {
                Source::read_one_of_many(self.call, name)
            } else if self.has_only_top {
                Source::read(self.call, name).and_then(Source::only_top).map(Some)
            } else {
                Source::read(self.call, name).map(Some)
            };
            let source = match read {
                Ok(Some(source)) => source,
                Ok(None) => {
                    rest.without_yaml.push(name.clone());
                    continue;
                }
                Err(failure) => {
                    rest.failures.push(failure);
                    continue;
                }
            };
            let read = if self.is_folder {
                source.tree_unless_template()
            } else {
                source.any_tree().map(Some)
            };
            let tree = match read {
                Ok(Some(tree)) => tree,
                Ok(None) => {
                    rest.templates.push(name.clone());
                    continue;
                }
                Err(failure) => {
                    rest.failures.push(failure);
                    continue;
                }
            };
            let places = match self.places(&source, &tree) {
                Ok(places) => places,
                Err(failure) => {
                    rest.failures.push(failure);
                    continue;
                }
            };
            path.look(&tree);
            conditions.iter_mut().for_each(|condition| condition.look(&tree));
            files_looked_at += 1;
            looked_at += places.looked_at;
            has_start |= places.problem.is_none();
            for (document, place) in places.left_out.iter().filter(|(_, place)| place.found.is_some()) {
                let file = (name.as_str(), &tree);
                let place = (*document, Some(place));
                self.choice
                    .conditions()
                    .add_empty(&mut empty, file, &self.address, place);
            }
            lacking += self.lacking(&places);
            let found = places.found.into_iter().filter_map(|(document, place)| {
                Some(Answered {
                    document,
                    path: place.path,
                    found: place.found?,
                })
            });
            let answers = Answers {
                name: source.shown_name(),
                tree: &tree,
                found: found.collect(),
            };
            if !answers.found.is_empty() {
                has_answer = true;
                show(&answers)?;
            }
        }
        if files_looked_at == 0 {
            return Ok(rest);
        }
        let spellings: Vec<_> = [&path].into_iter().chain(&conditions).collect();
        let words: Vec<_> = spellings.iter().map(|spelling| spelling.word()).collect();
        let mut mistakes = spellings
            .iter()
            .filter_map(|spelling| spelling.mistake(self.call, &words, &[&self.address]));
        if let Some(mistake) = mistakes.next() {
            rest.failures.push(mistake.in_file(shown_name(&self.word)));
            return Err(rest.into_failure());
        }
        for condition in &conditions {
            let only_deeper = condition.only_deeper(self.call);
            // the note names the deeper key already
            let note = only_deeper.map(|(message, _)| (message, String::new()));
            if let Some((message, tip)) = note.or_else(|| condition.idle(self.call)) {
                let tip = if tip.is_empty() { tip } else { format!(", {tip}") };
                say_note(format!("{}: {message}{tip}", shown_name(&self.word)));
            }
        }
        if !has_start && needs_language(typed) {
            rest.failures.push(no_language());
            return Err(rest.into_failure());
        }
        if !has_start {
            let (start, _) = self.address.split_before_stars();
            let start = if start.is_empty() { &self.address } else { &start };
            let message = none_has(&self.word, files_looked_at, &start.to_string());
            rest.failures.push(Failure::new(message).tip(path.advice(self.call)));
            return Err(rest.into_failure());
        }
        let place = shown_name(&self.word);
        if !has_answer {
            let meant = conditions.iter().find_map(|condition| condition.meant_value(self.call));
            let meant = meant.map(|tip| format!(", {tip}")).unwrap_or_default();
            rest.notes
                .push(self.nothing_found(looked_at, files_looked_at) + &path.close() + &meant);
        }
        if lacking > 0 {
            rest.notes
                .push(format!("{place}: {}", self.fits_without_value(lacking, has_answer)));
        }
        rest.notes.extend(empty.notes().map(|note| format!("{place}: {note}")));
        Ok(rest)
    }

    /// An error if one file lacks the part of the path in front of the first `[*]`.
    fn places(&self, source: &Source, tree: &Tree) -> Result<Places> {
        let explain = |problem: Problem| {
            let choice = &self.choice;
            choice.explain_missing(self.call, source, tree, &self.wanted, problem)
        };
        let places = self.choice.places(tree, None, &self.address).map_err(explain)?;
        match &places.problem {
            Some(problem) if !self.is_folder => Err(explain(problem.clone())),
            _ => Ok(places),
        }
    }

    /// How many entries or documents fit the conditions, but do not have the value.
    fn lacking(&self, places: &Places) -> usize {
        let star = self.address.count_stars();
        let mut conditions = self.choice.conditions().iter();
        if star == 0 {
            return if self.choice.has_conditions() {
                places.lacking
            } else {
                0
            };
        }
        if !conditions.any(|condition| condition.is_about_entries(&self.address)) {
            return 0;
        }
        let is_lacking = |(_, place): &&(usize, Match)| place.found.is_none() && place.entry(star).is_some();
        places.found.iter().filter(is_lacking).count()
    }

    fn fits_without_value(&self, count: usize, has_answer: bool) -> String {
        let star = self.address.count_stars();
        let (_, key) = self.address.split_at_star(star);
        let what = if star > 0 {
            entries(count)
        } else {
            plural(count, "document")
        };
        let what = if has_answer {
            what.replacen(' ', " more ", 1)
        } else {
            what
        };
        let (fit, have) = if count == 1 { ("fits", "has") } else { ("fit", "have") };
        format!("{what} {fit}, but {have} no {key}")
    }

    fn nothing_found(&self, looked_at: usize, files: usize) -> String {
        if self.is_folder {
            return format!("nothing found in {}", plural(files, "file"));
        }
        let name = shown_name(&self.word);
        let around = self.address.before_last_star();
        let what = match looked_at {
            _ if self.address.count_stars() == 0 => format!(", {} looked at", plural(looked_at, "document")),
            0 if self.address.is_only_for_existing() => String::new(),
            0 if around.is_empty() => ", the file has no entries".into(),
            0 => format!(", {around} has no entries"),
            _ => format!(", {} looked at", entries(looked_at)),
        };
        format!("{name}: nothing found{what}")
    }
}

/// Says that a path is in none of the files.
pub(super) fn none_has(word: &str, files: usize, path: &str) -> String {
    match files {
        0 => format!("no file in {word} could be looked at"),
        1 => format!("the only file in {word} has no {path}"),
        _ => format!("none of the {files} files has {path}"),
    }
}

/// Says that no document in the files fits these conditions, such as `with kind=Deployment`.
pub(super) fn none_has_document(word: &str, files: usize, conditions: &str) -> String {
    match files {
        0 => format!("no file in {word} could be looked at"),
        1 => format!("the only file in {word} has no document {conditions}"),
        _ => format!("none of the {files} files has a document {conditions}"),
    }
}

/// `1 entry`, `2 entries`
pub(super) fn entries(count: usize) -> String {
    if count == 1 {
        "1 entry".into()
    } else {
        format!("{count} entries")
    }
}

impl Rest {
    fn into_failure(self) -> Failure {
        say_templates(&self.templates);
        say_without_yaml(&self.without_yaml);
        Failure::all(self.failures).err().unwrap_or_default()
    }

    pub(super) fn has_failures(&self) -> bool {
        !self.failures.is_empty()
    }

    pub(super) fn add(&mut self, failure: Failure) {
        self.failures.push(failure);
    }

    pub(super) fn finish(self) -> Result<Answer> {
        say_templates(&self.templates);
        say_without_yaml(&self.without_yaml);
        self.notes.iter().for_each(say_note);
        Failure::all(self.failures)?;
        Ok(Answer::Fine)
    }
}
