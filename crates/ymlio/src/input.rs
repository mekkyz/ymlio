//! Reading files, folders and standard input.

use crate::broken;
use crate::command_line::{Call, shell_word};
use crate::failure::{Cause, Failure, Result};
use crate::files::{Options, StoppedRuns, read_content, repair, unfinished};
use crate::output::say_messages;
use std::fs;
use std::io::{Error, ErrorKind, IsTerminal, Read};
use std::path::{Component, Path};
use std::sync::{Mutex, MutexGuard, PoisonError};
use ymlio_core::lint::lint_as;
use ymlio_core::suggest::closest;
use ymlio_core::text::on_one_line;
use ymlio_core::{
    Json, PartFormat, Problem, Settings, Tree, is_toml_name, is_yaml_name, parse_named, parse_only_json,
    parse_settings, parse_toml, reads_as_toml, text,
};

pub(crate) const STANDARD_INPUT: &str = "-";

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
pub(crate) fn json_of(name: &str) -> Json {
    let path = std::path::absolute(name).ok().filter(|_| name != STANDARD_INPUT);
    Json::of_name(&path.map_or(name.into(), |path| path.to_string_lossy().into_owned()))
}

/// True for the names of YAML and of JSON files.
pub(crate) fn is_known_name(name: &str) -> bool {
    is_yaml_name(name) || Json::of_name(name).is_named()
}

pub(crate) fn explain(call: &Call, name: &str, error: &Error) -> Failure {
    let shown = on_one_line(name);
    if Path::new(name).is_dir() {
        let paths = format!(
            "name a file in it, or list the values of all files with {}",
            format_args!("ymlio paths {}", shell_word(name))
        );
        return Failure::new(format!("{shown} is a folder")).tip(paths);
    }
    match error.kind() {
        ErrorKind::NotFound => {
            let failure = Failure::new(format!("there is no file {shown}"));
            match similar_name(name, |entry| entry.to_str().is_some_and(is_known_name)) {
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
    let entries = fs::read_dir(folder.unwrap_or(Path::new("."))).ok()?;
    let names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.path()).filter(|path| is_wanted(path)))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_string()))
        .filter(|name| !name.contains(['\n', '\r']))
        .collect();
    let same_start =
        |name: &&str| name.rsplit_once('.').map(|(start, _)| start) == wrong.rsplit_once('.').map(|(start, _)| start);
    let known = || names.iter().map(String::as_str);
    let similar = known().find(same_start).or_else(|| closest(wrong, known()))?;
    Some(match folder {
        Some(folder) => joined(&folder.to_string_lossy(), similar),
        None => similar.to_string(),
    })
}

pub(crate) struct Source {
    pub(crate) name: String,
    pub(crate) text: String,
}

impl Source {
    pub(crate) fn read(call: &Call, name: &str) -> Result<Source> {
        let content = read(call, name)?;
        Ok(Source {
            name: name.to_string(),
            text: decode(name, &content)?.to_string(),
        })
    }

    pub(crate) fn shown_name(&self) -> &str {
        shown_name(&self.name)
    }

    pub(crate) fn tree(&self) -> Result<Tree<'_>> {
        refuse_other_languages(&self.name, &self.text)?;
        valid(self.shown_name(), &self.text)
    }

    /// For commands that also know TOML and `.env`.
    pub(crate) fn any_tree(&self) -> Result<Tree<'_>> {
        self.tree_named(&self.name)
    }

    /// In the language of a file with this name.
    fn tree_named(&self, name: &str) -> Result<Tree<'_>> {
        if reads_as_toml(name, &self.text) {
            valid_toml(self.shown_name(), &self.text)
        } else if let Some(settings) = Settings::of(name, &self.text) {
            valid_settings(self.shown_name(), &self.text, settings)
        } else {
            valid(self.shown_name(), &self.text)
        }
    }

    /// For one of two files. A pipe has no ending, so it is read like the other one.
    pub(crate) fn tree_beside(&self, other: &Source) -> Result<Tree<'_>> {
        let has_ending = Path::new(&self.name).extension().is_some();
        self.tree_named(if has_ending { &self.name } else { &other.name })
    }

    /// To take the file apart. YAML files cannot hold comments with `//`.
    pub(crate) fn tree_for_parts(&self, call: &Call, format: PartFormat) -> Result<Tree<'_>> {
        let tree = self.tree()?;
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
        if Json::of_name(&self.name) == Json::Never {
            let message = "this is a YAML file, and only a JSON file has .json files as parts";
            return Err(Failure::new(message).in_file(self.shown_name()).tip(TIP));
        }
        // standard input has no name that says JSON, but the flag does
        explained(self.shown_name(), parse_only_json(&self.text)).map_err(|failure| failure.tip(TIP))
    }

    /// True for a template that can only be read after it has run.
    pub(crate) fn is_for_later(&self) -> bool {
        !reads_as_toml(&self.name, &self.text)
            && Settings::of(&self.name, &self.text).is_none()
            && lint_as(self.text.as_bytes(), json_of(&self.name), &[]).is_ok_and(|report| report.template.is_some())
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

pub(crate) fn decode<'content>(name: &str, content: &'content [u8]) -> Result<&'content str> {
    text::decode(content).map_err(|problem| {
        let what = match problem.place {
            Some(place) => format!("this is not UTF-8 text, {} on line {}", problem.message, place.line),
            None => "this text is UTF-16, only UTF-8 is read".to_string(),
        };
        Failure::new(format!("{}: {what}", shown_name(name))).tip("save the file as UTF-8")
    })
}

/// For commands that only know YAML.
pub(crate) fn refuse_other_languages(name: &str, text: &str) -> Result<()> {
    let (language, sort) = match Settings::of(name, text) {
        _ if reads_as_toml(name, text) => ("TOML", " sort,"),
        Some(settings) => (settings.language(), ""),
        None => return Ok(()),
    };
    let message =
        format!("this is {language}, and only get, paths, set, delete, rename,{sort} lint, diff and log can read it");
    Err(Failure::new(message).in_file(name))
}

/// The same before a file is opened by other parts. They explain a file that cannot be read.
pub(crate) fn refuse_other_file(name: &str) -> Result<()> {
    let is_other = is_toml_name(name) || Settings::of_name(name).is_some();
    let content = is_other.then(|| read_content(Path::new(name)).ok()).flatten();
    match content.as_deref().map(text::decode) {
        Some(Ok(text)) => refuse_other_languages(name, text),
        _ => Ok(()),
    }
}

/// True for a file that is there and is read as `.env` or INI.
pub(crate) fn is_settings_file(name: &str) -> bool {
    let has_name = Settings::of_name(name).is_some();
    let content = has_name.then(|| read_content(Path::new(name)).ok()).flatten();
    let text = content.as_deref().and_then(|content| text::decode(content).ok());
    text.is_some_and(|text| Settings::of(name, text).is_some())
}

/// Reads a text as TOML, and explains a broken one.
fn valid_toml<'text>(name: &str, text: &'text str) -> Result<Tree<'text>> {
    parse_toml(text).valid().map_err(|problem| {
        let cause = Cause {
            code: "broken-toml",
            ..Cause::from(&problem)
        };
        let failure = Failure::new(format!("this is not valid TOML: {problem}")).in_file(name);
        failure.because(cause).tip(problem.hint)
    })
}

/// Reads a text as `.env` or INI. The message never shows a line of it.
fn valid_settings<'text>(name: &str, text: &'text str, settings: Settings) -> Result<Tree<'text>> {
    parse_settings(text, settings).valid().map_err(|problem| {
        let cause = Cause {
            code: if settings.is_env() { "broken-env" } else { "broken-ini" },
            ..Cause::from(&problem)
        };
        Failure::new(problem.to_string())
            .in_file(name)
            .because(cause)
            .tip(problem.hint)
    })
}

/// Reads a text as YAML or as a template, and explains a broken one.
pub(crate) fn valid<'text>(name: &str, text: &'text str) -> Result<Tree<'text>> {
    explained(name, parse_named(name, text)).map_err(|failure| match Settings::why_not(name, text) {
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
