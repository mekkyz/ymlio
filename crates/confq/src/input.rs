//! Reading files, folders and standard input.

use crate::broken;
use crate::command_line::{Call, shell_word};
use crate::failure::{Cause, Failure, Result};
use crate::fence;
use crate::files::{Options, StoppedRuns, read_content, repair, unfinished};
use crate::language::{is_given_for, is_markdown_name, parse_named, telling_name};
use crate::output::{say_messages, say_note};
use crate::search::hides_values;
use confq_core::lint::lint_in;
use confq_core::markdown::{Top, top};
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;
use confq_core::text::on_one_line;
use confq_core::{
    Json, Kind, Language, PartFormat, Problem, Settings, Tree, is_yaml_name, other_languages, parse_only_json, text,
};
use std::fs;
use std::io::{Error, ErrorKind, IsTerminal, Read};
use std::path::{Component, Path};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

pub(crate) const STANDARD_INPUT: &str = "-";
pub(crate) const ONLY_BY_PATTERN: &str =
    "JSON, TOML and Markdown files are only found with a pattern, such as '**/*.json' or '**/*.md'";
/// About a Markdown file.
pub(crate) const NO_END: &str = "the YAML at the top has no end, a second line with --- is missing";

pub(crate) fn shown_name(name: &str) -> &str {
    if name == STANDARD_INPUT { "standard input" } else { name }
}

static STOPPED_RUNS: Mutex<StoppedRuns> = Mutex::new(StoppedRuns::new());

pub(crate) fn read(call: &Call, name: &str) -> Result<Vec<u8>> {
    if name != STANDARD_INPUT {
        note_stopped(name);
        return read_content(Path::new(name)).map_err(|error| explain(call, name, &error));
    }
    check_input(call)?;
    let mut content = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut content)
        .map_err(|error| Failure::new(format!("standard input cannot be read: {error}")))?;
    Ok(content)
}

/// Says if a run was stopped while it wrote this file.
pub(crate) fn note_stopped(name: &str) {
    say_messages(&stopped_runs().notes(Path::new(name)));
}

/// Says if a run was stopped while it wrote into this folder.
pub(crate) fn note_stopped_in(folder: &str) {
    say_messages(stopped_runs().note_in(Path::new(folder)).as_slice());
}

/// Takes back what a stopped run did to a file. True if there was something.
pub(crate) fn settle(name: &str) -> Result<bool> {
    if name == STANDARD_INPUT {
        return Ok(false);
    }
    let notes = stopped_runs().take_back(Path::new(name), &Options::default())?;
    say_messages(&notes);
    Ok(!notes.is_empty())
}

/// Takes back what a stopped run did in a folder.
pub(crate) fn settle_folder(folder: &str) -> Result<()> {
    if unfinished(Path::new(folder)).is_some() {
        say_messages(&repair(Path::new(folder), &Options::default())?);
    }
    Ok(())
}

fn stopped_runs() -> MutexGuard<'static, StoppedRuns> {
    STOPPED_RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Without a pipe the program would wait for somebody to type a file, and seem to hang.
pub(crate) fn check_input(call: &Call) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        return Ok(());
    }
    let message = "nothing comes from standard input, so there is nothing to read";
    let command = call.command();
    Err(Failure::new(message).tip(format!("send a file to it: {} - < file.yml", command.trim_end())))
}

/// How a file is read. The folder counts too, as in `.vscode/settings.json`, also from inside of it.
pub(crate) fn language_of(name: &str) -> Language {
    let has_folder = name != STANDARD_INPUT && !is_given_for(name);
    let path = std::path::absolute(name).ok().filter(|_| has_folder);
    Language::of_name(&path.map_or(telling_name(name).into(), |path| path.to_string_lossy().into_owned()))
}

/// True for the names of YAML and of JSON files.
pub(crate) fn is_known_name(name: &str) -> bool {
    is_yaml_name(name) || Json::of_name(name).is_named()
}

pub(crate) fn explain(call: &Call, name: &str, error: &Error) -> Failure {
    let shown = on_one_line(name);
    if fence::is_open(Path::new(name)) && Path::new(name).is_dir() {
        let paths = format!(
            "name a file in it, or list the values of all files with {}",
            format_args!("{PROGRAM} paths {}", shell_word(name))
        );
        return Failure::new(format!("{shown} is a folder")).tip(paths);
    }
    match error.kind() {
        ErrorKind::NotFound => {
            let failure = Failure::new(format!("there is no file {shown}"));
            let language = Language::of_name(name);
            // a mistyped ending such as .tmol can be the one of each language
            let is_unknown = !is_known_name(name) && !is_markdown_name(name) && language.is_yaml();
            let is_other = |entry: &str| {
                let other = Language::of_name(entry);
                !other.is_yaml() && (is_unknown || other.word() == language.word())
            };
            let is_page = |entry: &str| is_markdown_name(name) && is_markdown_name(entry);
            let is_wanted = |entry: &str| is_known_name(entry) || is_page(entry) || is_other(entry);
            match similar_name(name, |entry| entry.to_str().is_some_and(is_wanted)) {
                Some(similar) => failure.tip(call.did_you_mean(name, &similar)),
                None => failure.tip("check the name and the folder you are in"),
            }
        }
        ErrorKind::PermissionDenied => Failure::new(format!("no permission to read {shown}")),
        _ => Failure::new(format!("{shown} cannot be read: {error}")),
    }
}

pub(crate) fn explain_folder(name: &str, error: &Error) -> Failure {
    let name = on_one_line(name);
    Failure::new(match error.kind() {
        ErrorKind::PermissionDenied => format!("no permission to read the folder {name}"),
        _ => format!("the folder {name} cannot be read: {error}"),
    })
}

/// The name in the same folder that was probably meant.
pub(crate) fn similar_name(name: &str, is_wanted: impl Fn(&Path) -> bool) -> Option<String> {
    let path = Path::new(name);
    let wrong = path.file_name()?.to_str()?;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let place = folder.unwrap_or(Path::new("."));
    let entries = fs::read_dir(place).ok().filter(|_| fence::is_open(place))?;
    let names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.path()).filter(|path| is_wanted(path)))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_string()))
        .filter(|name| !name.contains(['\n', '\r']))
        .collect();
    let start_of = |name: &str| Some(name.rsplit_once('.')?.0.to_string()).filter(|start| !start.is_empty());
    let mut same_start: Vec<&str> = names.iter().map(String::as_str).collect();
    same_start.retain(|name| start_of(name).is_some_and(|same| start_of(wrong) == Some(same)));
    same_start.sort_unstable();
    let same_start = closest(wrong, same_start.iter().copied()).or(same_start.first().copied());
    let similar = same_start.or_else(|| closest(wrong, names.iter().map(String::as_str)))?;
    Some(match folder {
        Some(folder) => joined(&folder.to_string_lossy(), similar),
        None => similar.to_string(),
    })
}

#[derive(Default)]
pub(crate) struct Source {
    pub(crate) name: String,
    /// The whole file.
    pub(crate) text: String,
    /// Where the YAML at the top of a Markdown file ends. `None` if all of the text is read.
    pub(crate) yaml_end: Option<usize>,
}

/// The YAML at the top of a Markdown file, or all of the text.
pub(crate) fn yaml_of<'text>(name: &str, text: &'text str) -> &'text str {
    parts_of(name, text).0
}

/// The YAML at the top of a Markdown file and the page below it, or all of the text and nothing.
pub(crate) fn parts_of<'text>(name: &str, text: &'text str) -> (&'text str, &'text str) {
    let end = match top(text) {
        Top::Yaml(end) if is_markdown_name(name) => end,
        _ => text.len(),
    };
    text.split_at_checked(end).unwrap_or((text, ""))
}

/// Says nothing about the page of a Markdown file, because it is no broken YAML.
pub(crate) fn needs_whole(what: &str, word: &str) -> Failure {
    let message = format!("{what} cannot read only the YAML at the top of a Markdown file");
    let tip = format!("{PROGRAM} paths {} lists it, and set changes it", shell_word(word));
    Failure::new(message).tip(tip)
}

impl Source {
    pub(crate) fn read(call: &Call, name: &str) -> Result<Source> {
        let content = read(call, name)?;
        Ok(Source {
            name: name.to_string(),
            text: decode(name, &content)?.to_string(),
            ..Source::default()
        })
    }

    /// Does the work with the whole file, as 1.0 did. If that fails, with the YAML at the top of a Markdown file.
    pub(crate) fn work_on<Done>(
        call: &Call,
        name: &str,
        work: impl Fn(&Source) -> Result<Done>,
    ) -> Result<(Source, Done)> {
        let source = Source::read(call, name)?;
        let source = match work(&source) {
            // a test of a patch that failed is an answer
            Err(failure) if is_markdown_name(name) && !failure.is_difference => source.only_top_after(failure)?,
            done => return Ok((source, done?)),
        };
        let done = work(&source)?;
        Ok((source, done))
    }

    /// For the second try. If there is no YAML at the top, but the whole file has keys, the first failure was right.
    pub(crate) fn only_top_after(self, first: Failure) -> Result<Source> {
        if !matches!(top(&self.text), Top::Yaml(_)) && self.has_keys() {
            return Err(first);
        }
        self.only_top()
    }

    fn has_keys(&self) -> bool {
        self.tree().is_ok_and(|tree| {
            let root = tree.documents().first().and_then(|document| document.root);
            root.is_some_and(|root| tree.node(root).kind == Kind::Map)
        })
    }

    /// One of many files. `None` for a Markdown file without YAML at the top.
    pub(crate) fn read_one_of_many(call: &Call, name: &str) -> Result<Option<Source>> {
        let source = Source::read(call, name)?;
        if !is_markdown_name(name) {
            return Ok(Some(source));
        }
        if top(&source.text) == Top::Nothing {
            return Ok(None);
        }
        source.only_top().map(Some)
    }

    /// An error if there is nothing for the interactive view to show, as in a Markdown file without YAML at the top.
    pub(crate) fn check_for_view(self) -> Result<()> {
        match self.tree().err().filter(|_| is_markdown_name(&self.name)) {
            Some(failure) => self.only_top_after(failure).map(drop),
            None => Ok(()),
        }
    }

    /// An error if a Markdown file has no YAML at the top.
    pub(crate) fn only_top(mut self) -> Result<Source> {
        let failure = match top(&self.text) {
            Top::Yaml(end) => {
                self.yaml_end = Some(end);
                return Ok(self);
            }
            Top::NoEnd => Failure::new(NO_END),
            Top::Nothing if self.has_toml_at_top() => Failure::new(format!(
                "this page has TOML at the top, between two lines of +++, and {PROGRAM} only reads YAML there"
            )),
            Top::Nothing => Failure::new("this Markdown file has no YAML at the top")
                .tip("it has to start with a line ---, and a second one ends the YAML"),
        };
        Err(failure.in_file(self.shown_name()))
    }

    /// As Hugo reads it.
    fn has_toml_at_top(&self) -> bool {
        let first = self.text.trim_start_matches('\u{feff}').lines().next();
        first.is_some_and(|line| line.trim_end() == "+++")
    }

    /// The whole file with this YAML. An error if the YAML would end at another line then.
    pub(crate) fn with_yaml(&self, yaml: &str) -> Result<String> {
        let whole = format!("{yaml}{}", self.below());
        if self.yaml_end.is_none() || top(&whole) == Top::Yaml(yaml.len()) {
            return Ok(whole);
        }
        let message = "after this change, the YAML at the top would end at another line";
        Err(Failure::new(message).in_file(self.shown_name()))
    }

    /// Says if a change is in the text of a Markdown file, as in 1.0.
    pub(crate) fn note_change_below(&self, after: &str) {
        if !is_markdown_name(&self.name) || self.text == after {
            return;
        }
        let ((yaml, page), (new_yaml, new_page)) = (parts_of(&self.name, &self.text), parts_of(&self.name, after));
        let has_no_top = top(&self.text) == Top::Nothing;
        if has_no_top || page != new_page {
            let message = if has_no_top || yaml == new_yaml {
                "this changes the text of the page, not the YAML at the top"
            } else if after.ends_with(page) {
                "after this change, the YAML at the top starts or ends at another line"
            } else {
                "this changes the YAML at the top and the text of the page"
            };
            say_note(format!("{}: {message}", self.name));
        }
    }

    /// What is not read. Empty if all of the text is.
    pub(crate) fn below(&self) -> &str {
        self.text.get(self.yaml().len()..).unwrap_or_default()
    }

    /// What is read, for a Markdown file without the page below.
    pub(crate) fn yaml(&self) -> &str {
        self.yaml_end.and_then(|end| self.text.get(..end)).unwrap_or(&self.text)
    }

    pub(crate) fn shown_name(&self) -> &str {
        shown_name(&self.name)
    }

    pub(crate) fn tree(&self) -> Result<Tree<'_>> {
        note_language(&self.name, &self.text);
        refuse_other_languages(&self.name, &self.text)?;
        valid(self.shown_name(), self.yaml())
    }

    /// For what cannot work with only the YAML at the top of a Markdown file.
    pub(crate) fn whole_tree(&self, what: &str) -> Result<Tree<'_>> {
        self.tree().map_err(|failure| self.or_needs_whole(failure, what))
    }

    /// The failure, or for a Markdown file that the command needs all of it.
    pub(crate) fn or_needs_whole(&self, failure: Failure, what: &str) -> Failure {
        if is_markdown_name(&self.name) {
            self.needs_whole(what)
        } else {
            failure
        }
    }

    /// See [`needs_whole`].
    pub(crate) fn needs_whole(&self, what: &str) -> Failure {
        needs_whole(what, &self.name).in_file(self.shown_name())
    }

    /// For commands that also know TOML and `.env`.
    pub(crate) fn any_tree(&self) -> Result<Tree<'_>> {
        self.tree_named(&self.name)
    }

    /// In the language of a file with this name.
    fn tree_named(&self, name: &str) -> Result<Tree<'_>> {
        let shown = self.shown_name();
        let language = match Language::of_name(telling_name(name)) {
            Language::Yaml(_) => Language::of_name(telling_name(shown)),
            other => other,
        };
        if language.is_yaml() {
            note_language(&self.name, &self.text);
        }
        let text = self.yaml();
        let mut tree = language.parse(text);
        if fence::is_closed() && hides_values(shown) {
            tree = tree.quiet();
        }
        match tree.settings() {
            Some(settings) => valid_settings(shown, tree, settings),
            None if tree.is_toml() => valid_toml(shown, tree),
            None if tree.is_hcl() => valid_hcl(shown, tree),
            None => valid_yaml(shown, tree, text),
        }
    }

    /// For one of two files. A pipe has no ending, so it is read like the other one.
    pub(crate) fn tree_beside(&self, other: &Source) -> Result<Tree<'_>> {
        // .env and .npmrc have no ending, but the name says what they are
        let is_known = self.name != STANDARD_INPUT && !language_of(&self.name).is_yaml();
        let has_ending = is_known || Path::new(&self.name).extension().is_some() || is_given_for(&self.name);
        self.tree_named(if has_ending { &self.name } else { &other.name })
    }

    /// To take the file apart. YAML files cannot hold comments with `//`.
    pub(crate) fn tree_for_parts(&self, call: &Call, format: PartFormat) -> Result<Tree<'_>> {
        let tree = self.whole_tree(&call.command())?;
        let in_file = |problem: Problem| Failure::from(problem).in_file(self.shown_name());
        tree.check_single_value().map_err(in_file)?;
        if format == PartFormat::Json {
            return self.json_tree(tree);
        }
        let tip = || format!("{} works with .json files", call.with("--json"));
        let other = tree.for_yaml_parts().map_err(|problem| in_file(problem).tip(tip()))?;
        Ok(other.unwrap_or(tree))
    }

    fn json_tree<'text>(&'text self, tree: Tree<'text>) -> Result<Tree<'text>> {
        const TIP: &str = "leave out --json, then the parts are .yml files";
        if tree.is_json() {
            return Ok(tree);
        }
        if Json::of_name(telling_name(&self.name)) == Json::Never {
            let message = "this is a YAML file, and only a JSON file has .json files as parts";
            return Err(Failure::new(message).in_file(self.shown_name()).tip(TIP));
        }
        // standard input has no name that says JSON, but the flag does
        explained(self.shown_name(), parse_only_json(&self.text)).map_err(|failure| failure.tip(TIP))
    }

    /// True for a template that can only be read after it has run.
    pub(crate) fn is_for_later(&self) -> bool {
        lint_in(self.yaml().as_bytes(), language_of(&self.name), &[]).is_ok_and(|report| report.template.is_some())
    }

    /// For one of many files. `None` for a template, also if it can only be read after it has run.
    pub(crate) fn tree_unless_template(&self) -> Result<Option<Tree<'_>>> {
        match self.any_tree() {
            Ok(tree) => Ok(Some(tree).filter(|tree| !tree.is_template())),
            Err(_) if self.is_for_later() => Ok(None),
            Err(failure) => Err(failure),
        }
    }
}

/// Says once that a pipe is read as YAML, because it has no name.
pub(crate) fn note_language(name: &str, text: &str) {
    static SAID: Once = Once::new();
    if name != STANDARD_INPUT || is_given_for(name) {
        return;
    }
    let found = other_languages(text);
    let Some(first) = found.first() else {
        return;
    };
    let words: Vec<&str> = found.iter().map(|language| language.word()).collect();
    let words = match words.as_slice() {
        [others @ .., last] if !others.is_empty() => format!("{} or {last}", others.join(", ")),
        _ => words.concat(),
    };
    let word = match first {
        Language::Toml => "toml",
        Language::Hcl(_) => "hcl",
        Language::Settings(settings) if settings.is_env() => "env",
        _ => "ini",
    };
    SAID.call_once(|| {
        say_note(format!(
            "standard input is read as YAML, but this looks like {words}. Say what it is, as in --language {word}"
        ));
    });
}

pub(crate) fn decode<'content>(name: &str, content: &'content [u8]) -> Result<&'content str> {
    text::decode(content).map_err(|problem| {
        let what = match problem.place {
            Some(place) => format!("this is not UTF-8 text, {} on line {}", problem.message, place.line),
            None => "this text is UTF-16, only UTF-8 is read".to_string(),
        };
        Failure::new(format!("{}: {what}", shown_name(name))).tip("save the file as UTF-8")
    })
}

/// True for YAML and JSON, also in a file whose name stands for another language.
pub(crate) fn is_yaml_text(language: Language, text: &str) -> bool {
    let tree = language.parse(text);
    !tree.is_toml() && !tree.is_hcl() && !tree.is_settings()
}

/// For commands that only know YAML.
pub(crate) fn refuse_other_languages(name: &str, text: &str) -> Result<()> {
    let language = Language::of_name(telling_name(name));
    if language.is_yaml() || is_yaml_text(language, text) {
        return Ok(());
    }
    Err(refusal(name, language))
}

fn refusal(name: &str, language: Language) -> Failure {
    let only_there = match language {
        Language::Toml => " rename, sort,",
        Language::Settings(_) => " rename,",
        _ => "",
    };
    let language = language.word();
    let message =
        format!("this is {language}, and only get, paths, set, delete,{only_there} lint, diff and log can read it");
    Failure::new(message).in_file(shown_name(name))
}

/// The same before a file is opened by other parts. They explain a file that cannot be read.
pub(crate) fn refuse_other_file(name: &str) -> Result<()> {
    let language = Language::of_name(telling_name(name));
    if is_given_for(name) && !language.is_yaml() {
        return Err(refusal(name, language));
    }
    let is_other = !language.is_yaml();
    let content = is_other.then(|| read_content(Path::new(name)).ok()).flatten();
    match content.as_deref().map(text::decode) {
        Some(Ok(text)) => refuse_other_languages(name, text),
        _ => Ok(()),
    }
}

/// True for a file that is there and is read as `.env` or INI.
pub(crate) fn is_settings_file(name: &str) -> bool {
    let has_name = matches!(Language::of_name(telling_name(name)), Language::Settings(_));
    if is_given_for(name) {
        return has_name;
    }
    let content = has_name.then(|| read_content(Path::new(name)).ok()).flatten();
    let text = content.as_deref().and_then(|content| text::decode(content).ok());
    text.is_some_and(|text| Settings::of(name, text).is_some())
}

/// The tree of a TOML file, or the explanation of its mistake.
fn valid_toml<'text>(name: &str, tree: Tree<'text>) -> Result<Tree<'text>> {
    tree.valid().map_err(|problem| {
        let (code, message) = match problem.code {
            "too-deep" => ("deep-toml", problem.to_string()),
            _ => ("broken-toml", format!("this is not valid TOML: {problem}")),
        };
        broken_file(name, problem, code, message)
    })
}

/// The same for HCL.
fn valid_hcl<'text>(name: &str, tree: Tree<'text>) -> Result<Tree<'text>> {
    tree.valid().map_err(|problem| {
        let message = format!("this is not valid HCL: {problem}");
        broken_file(name, problem, "broken-hcl", message)
    })
}

/// The tree of a `.env` or INI file, or the explanation of its mistake. The message never shows a line of it.
fn valid_settings<'text>(name: &str, tree: Tree<'text>, settings: Settings) -> Result<Tree<'text>> {
    tree.valid().map_err(|problem| {
        let code = if settings.is_env() { "broken-env" } else { "broken-ini" };
        let message = problem.to_string();
        broken_file(name, problem, code, message)
    })
}

fn broken_file(name: &str, problem: Problem, code: &'static str, message: String) -> Failure {
    let cause = Cause {
        code,
        ..Cause::from(&problem)
    };
    Failure::new(message).in_file(name).because(cause).tip(problem.hint)
}

/// Reads a text as YAML or as a template, and explains a broken one.
pub(crate) fn valid<'text>(name: &str, text: &'text str) -> Result<Tree<'text>> {
    valid_yaml(name, parse_named(name, text), text)
}

/// The tree, or why a file such as `nginx.conf` is neither YAML nor INI, or the explanation of its first mistake.
fn valid_yaml<'text>(name: &str, tree: Tree<'text>, text: &str) -> Result<Tree<'text>> {
    explained(name, tree).map_err(|failure| match Settings::why_not(name, text) {
        Some(reason) => Failure::new(reason).in_file(name),
        None => failure,
    })
}

/// The tree, or the explanation of its first mistake.
pub(crate) fn explained<'text>(name: &str, tree: Tree<'text>) -> Result<Tree<'text>> {
    match broken::explain(name, &tree) {
        Some(broken) => Err(broken.into()),
        None => Ok(tree),
    }
}

/// Reads a part. YAML has no comments with `//`.
pub(crate) fn valid_part<'text>(name: &str, text: &'text str) -> Result<Tree<'text>> {
    let tree = valid(name, text)?;
    if tree.is_json() && tree.comments().next().is_some() {
        let message = "this part is JSON with comments, and YAML cannot hold them";
        return Err(Failure::new(message).in_file(name));
    }
    Ok(tree)
}

/// The explanation of the first broken file, if there is one.
pub(crate) fn broken_one<'file>(files: impl IntoIterator<Item = (&'file str, &'file str)>) -> Option<Failure> {
    files.into_iter().find_map(|(name, text)| valid(name, text).err())
}

/// Leaves out the line that versions before 1.0 wrote at the top.
pub(crate) fn without_old_header(text: &str) -> &str {
    let is_header = |line: &str| {
        let version = line
            .strip_prefix("# This file is generated by ymlio v")
            .and_then(|rest| {
                rest.trim_end_matches([' ', '\t'])
                    .strip_suffix(". Do not edit manually.")
            });
        version.is_some_and(|version| {
            !version.is_empty() && version.bytes().all(|byte| byte == b'.' || byte.is_ascii_digit())
        })
    };
    let end = text.find(['\n', '\r']).unwrap_or(text.len());
    match text.split_at_checked(end) {
        Some((first, rest)) if is_header(first) => rest,
        _ => text,
    }
}

pub(crate) fn is_same_file(one: impl AsRef<Path>, two: impl AsRef<Path>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |path: &Path| fs::metadata(path).ok().map(|found| (found.dev(), found.ino()));
        identity(one.as_ref()).is_some_and(|found| Some(found) == identity(two.as_ref()))
    }
    #[cfg(not(unix))]
    {
        let real = |path: &Path| fs::canonicalize(path).ok();
        real(one.as_ref()).is_some_and(|found| Some(found) == real(two.as_ref()))
    }
}

/// True if the name never leads out of the folder where it starts.
pub(crate) fn is_inside(name: &Path) -> bool {
    let mut depth = 0_usize;
    let mut parts = name.components();
    let stays = parts.all(|part| match part {
        Component::Normal(_) => {
            depth += 1;
            true
        }
        Component::ParentDir => {
            depth = depth.wrapping_sub(1);
            depth != usize::MAX
        }
        Component::CurDir => true,
        Component::RootDir | Component::Prefix(_) => false,
    });
    stays && !name.as_os_str().is_empty()
}

/// Reads a file below a folder. `None` if a link leads out of the folder.
pub(crate) fn read_below(folder: &Path, name: &str) -> std::io::Result<Option<Vec<u8>>> {
    let place = fs::canonicalize(folder.join(name))?;
    // a pipe or a device could keep the program waiting forever
    if !fs::metadata(&place)?.is_file() {
        return Err(Error::other("this is not a regular file"));
    }
    if place.starts_with(fs::canonicalize(folder)?) {
        read_content(&place).map(Some)
    } else {
        Ok(None)
    }
}

/// Joins with `/`, which Windows understands too, and without `./` in front.
pub(crate) fn joined(folder: &str, name: &str) -> String {
    let short = folder.strip_prefix("./").unwrap_or(folder);
    let folder = short.trim_end_matches(['/', '\\']);
    if folder == "." || short.is_empty() {
        return name.to_string();
    }
    format!("{folder}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_header_of_old_versions_is_left_out() {
        let header = "# This file is generated by ymlio v0.1.5. Do not edit manually.";
        for (text, expected) in [
            (format!("{header}\na: 1\n"), "\na: 1\n"),
            (format!("{header}  \r\na: 1\n"), "\r\na: 1\n"),
            (header.to_string(), ""),
        ] {
            assert_eq!(without_old_header(&text), expected);
        }
        for text in [format!("{header} Really.\na: 1\n"), "a: 1\n".into(), String::new()] {
            assert_eq!(without_old_header(&text), text);
        }
    }

    #[test]
    fn the_yaml_at_the_top_has_to_end_where_it_did() {
        let source = Source {
            name: "post.md".into(),
            text: "---\na: 1\n---\n# Title\n".into(),
            ..Source::default()
        };
        let source = source.only_top().unwrap();
        assert_eq!(source.yaml(), "---\na: 1\n");
        for yaml in ["---\na: 2\n", "---\n", "---\na: |\n  ---\n"] {
            assert_eq!(source.with_yaml(yaml), Ok(format!("{yaml}---\n# Title\n")));
        }
        for yaml in [
            "",
            "a: 2\n",
            "--- a\n",
            "---\na: 2",
            "---\na: 2\n...\n",
            "---\na: 2\n---\nb: 3\n",
        ] {
            let failure = source.with_yaml(yaml).unwrap_err();
            let message = "post.md: after this change, the YAML at the top would end at another line";
            assert_eq!(failure.messages[0].text, message, "{yaml:?}");
        }
    }

    #[test]
    fn names_that_lead_out_are_noticed() {
        for (name, expected) in [
            ("a/b", true),
            ("a/../b", true),
            ("./a", true),
            ("a/../../b", false),
            ("../a", false),
            ("/a", false),
            ("", false),
        ] {
            assert_eq!(is_inside(Path::new(name)), expected, "{name}");
        }
    }

    #[test]
    fn names_are_joined_without_needless_parts() {
        for (folder, expected) in [
            (".", "a.yml"),
            ("./", "a.yml"),
            ("out/", "out/a.yml"),
            ("./out", "out/a.yml"),
            ("", "a.yml"),
            ("/", "/a.yml"),
        ] {
            assert_eq!(joined(folder, "a.yml"), expected, "{folder}");
        }
    }
}
