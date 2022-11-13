//! Tells git to use ymlio for YAML files, and takes it back. Only on demand, and every changed line is reported.

use crate::files::{Options, Planned, Problems, write, write_file};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use ymlio_core::{Problem, Result};

/// If ymlio is missing or stops with an error, git merges the file itself. Otherwise the file would hold only our version.
const DRIVER: &str = "ymlio merge --git %O %A %B %L %P %X %Y; code=$?; if [ $code -gt 1 ]; then git merge-file \
                      --marker-size=%L -L ours -L base -L theirs %A %O %B; code=$?; fi; exit $code";
const NAME: &str = "merge YAML files entry by entry";
const FIRST: &str = "# ymlio merge --install";
const LAST: &str = "# end of ymlio merge --install";

/// Where git is told about it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Place {
    /// Only in the repository around this folder, and only on this computer.
    Repository(PathBuf),
    /// In all repositories of this person.
    Everywhere,
}

/// The lines that change in one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Report {
    /// The file.
    pub file: PathBuf,
    /// Lines that go.
    pub removed: Vec<String>,
    /// Lines that are new.
    pub added: Vec<String>,
}

struct Git<'a> {
    place: &'a Place,
}

impl Git<'_> {
    fn command(&self) -> Command {
        let mut command = Command::new("git");
        if let Place::Repository(folder) = self.place {
            command.arg("-C").arg(folder);
        }
        command.args(["-c", "core.fsmonitor=false"]).env("LC_ALL", "C");
        command.stdin(Stdio::null());
        command
    }

    /// What git prints, `None` if it ends with this code.
    fn ask(&self, arguments: &[&str], nothing: Option<i32>) -> Result<Option<String>> {
        let output = self.command().args(arguments).output().map_err(|error| {
            let message = format!("git could not be started: {error}");
            Problem::new("no-git", message, "install git first")
        })?;
        if output.status.success() {
            return Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
        }
        if nothing.is_some() && output.status.code() == nothing {
            return Ok(None);
        }
        let reason = String::from_utf8_lossy(&output.stderr);
        let reason = reason.trim().trim_start_matches("fatal: ");
        if reason.starts_with("not a git repository") {
            let hint = "go into a repository, or use --global for all repositories";
            return Err(Problem::new(
                "no-repository",
                "this folder is in no git repository",
                hint,
            ));
        }
        Err(Problem::new("git", format!("git said: {reason}"), ""))
    }

    fn scope(&self) -> &'static str {
        match self.place {
            Place::Repository(_) => "--local",
            Place::Everywhere => "--global",
        }
    }

    fn get(&self, key: &str) -> Result<Option<String>> {
        let answer = self.ask(&["config", self.scope(), "--get", key], Some(1))?;
        Ok(answer.map(|answer| answer.trim_end_matches('\n').to_string()))
    }

    /// The file with the settings, as git finds it.
    fn settings_file(&self) -> Result<PathBuf> {
        match self.place {
            Place::Repository(_) => Ok(self.folder()?.join("config")),
            Place::Everywhere => {
                let listed = self.ask(&["config", "--global", "--list", "--show-origin", "-z"], Some(128))?;
                let first = listed
                    .iter()
                    .flat_map(|list| list.split('\0'))
                    .next()
                    .unwrap_or_default();
                match first.strip_prefix("file:") {
                    Some(file) => Ok(PathBuf::from(file)),
                    None => Ok(home()?.join(".gitconfig")),
                }
            }
        }
    }

    /// The folder `.git`, the common one for several working folders.
    fn folder(&self) -> Result<PathBuf> {
        let answer = self.ask(&["rev-parse", "--git-common-dir"], None)?.unwrap_or_default();
        let answer = PathBuf::from(answer.trim_end_matches('\n'));
        let around = match self.place {
            Place::Repository(folder) => folder.clone(),
            Place::Everywhere => PathBuf::new(),
        };
        Ok(around.join(answer))
    }

    fn attributes_file(&self) -> Result<PathBuf> {
        if let Place::Repository(_) = self.place {
            return Ok(self.folder()?.join("info").join("attributes"));
        }
        let given = self.ask(
            &["config", "--global", "--type=path", "--get", "core.attributesFile"],
            Some(1),
        )?;
        if let Some(given) = given {
            return Ok(PathBuf::from(given.trim_end_matches('\n')));
        }
        let folder = match std::env::var_os("XDG_CONFIG_HOME").filter(|folder| !folder.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => home()?.join(".config"),
        };
        Ok(folder.join("git").join("attributes"))
    }

    /// YAML files with a merge setting of their own, with this setting as it is written in such a file.
    fn own_settings(&self) -> Result<Vec<(String, String)>> {
        let Place::Repository(_) = self.place else {
            return Ok(Vec::new());
        };
        let top = self.ask(&["rev-parse", "--show-toplevel"], Some(128))?;
        let Some(top) = top else { return Ok(Vec::new()) };
        let top = Place::Repository(PathBuf::from(top.trim_end_matches('\n')));
        let git = Git { place: &top };
        let files = git
            .ask(&["ls-files", "-z", "--", "*.yml", "*.yaml"], None)?
            .unwrap_or_default();
        let files: Vec<&str> = files.split('\0').filter(|file| !file.is_empty()).collect();
        let mut found = Vec::new();
        for part in files.chunks(500) {
            let arguments: Vec<&str> = ["check-attr", "-z", "merge", "--"]
                .into_iter()
                .chain(part.iter().copied())
                .collect();
            let answer = git.ask(&arguments, None)?.unwrap_or_default();
            let fields: Vec<&str> = answer.split('\0').collect();
            for field in fields.as_chunks::<3>().0 {
                let [file, _, value] = field;
                let setting = match *value {
                    "unspecified" | "ymlio" => continue,
                    "set" => "merge".to_string(),
                    "unset" => "-merge".to_string(),
                    value => format!("merge={value}"),
                };
                found.push((pattern(file), setting));
            }
        }
        Ok(found)
    }
}

fn home() -> Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| Problem::new("no-home", "there is no home folder", "set the variable HOME"))
}

/// A file as a line of the attributes has it: from the top of the repository, without special meaning.
fn pattern(file: &str) -> String {
    let mut text = String::from("/");
    for character in file.chars() {
        if matches!(character, '*' | '?' | '[' | '\\') {
            text.push('\\');
        }
        text.push(character);
    }
    if text.contains(|character: char| character.is_whitespace() || character == '"' || character.is_control()) {
        let inner = text
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        return format!("\"{inner}\"");
    }
    text
}

/// The lines of ymlio in a file with attributes, and the file without them. Other lines stay byte for byte.
fn divide(text: &str) -> (Vec<String>, String) {
    let (mut own, mut others) = (Vec::new(), String::new());
    let mut is_own = false;
    for line in text.split_inclusive('\n') {
        let word = line.trim_end_matches(['\n', '\r']);
        is_own |= word == FIRST;
        if is_own {
            own.push(word.to_string());
        } else {
            others.push_str(line);
        }
        is_own &= word != LAST;
    }
    (own, others)
}

fn read_attributes(file: &Path) -> Result<String> {
    match std::fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| {
            let message = format!("{} is not UTF-8", file.display());
            Problem::new(
                "unreadable",
                message,
                "save it as UTF-8, or add the line *.yml merge=ymlio yourself",
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(Problem::new("file-access", format!("{}: {error}", file.display()), "")),
    }
}

/// Sets ymlio up as the merge for `*.yml` and `*.yaml`. The report names every line that changes.
/// An empty report means that all of it is there already.
pub fn install(place: &Place, dry_run: bool) -> Result<Vec<Report>, Problems> {
    let git = Git { place };
    let attributes_file = git.attributes_file()?;
    let mut reports = Vec::new();
    let old = [git.get("merge.ymlio.name")?, git.get("merge.ymlio.driver")?];
    let new = [NAME, DRIVER];
    if old.iter().map(Option::as_deref).ne(new.map(Some)) {
        let lines = |values: [Option<&str>; 2]| -> Vec<String> {
            let names = ["name", "driver"].into_iter().zip(values);
            let lines = names.filter_map(|(name, value)| Some(format!("\t{name} = {}", value?)));
            let lines: Vec<String> = lines.collect();
            let head = (!lines.is_empty()).then(|| "[merge \"ymlio\"]".to_string());
            head.into_iter().chain(lines).collect()
        };
        reports.push(Report {
            file: git.settings_file()?,
            removed: lines(old.each_ref().map(Option::as_deref)),
            added: lines(new.map(Some)),
        });
    }
    let text = read_attributes(&attributes_file)?;
    let (before, others) = divide(&text);
    // the old lines must not count as a setting of their own
    let own: Vec<(String, String)> = git.own_settings()?;
    let mut lines = vec![
        FIRST.to_string(),
        "*.yml merge=ymlio".to_string(),
        "*.yaml merge=ymlio".to_string(),
    ];
    let kept = before.iter().filter(|line| line.starts_with(['/', '"'])).cloned();
    let found = own.into_iter().map(|(file, setting)| format!("{file} {setting}"));
    let mut special: Vec<String> = kept.chain(found).collect();
    special.sort();
    special.dedup();
    lines.extend(special);
    lines.push(LAST.to_string());
    if before != lines {
        reports.push(Report {
            file: attributes_file.clone(),
            removed: before,
            added: lines.clone(),
        });
    }
    if dry_run || reports.is_empty() {
        return Ok(reports);
    }
    for (key, value) in [("merge.ymlio.name", NAME), ("merge.ymlio.driver", DRIVER)] {
        git.ask(&["config", git.scope(), key, value], None)?;
    }
    let mut content = others;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    for line in &lines {
        content.push_str(line);
        content.push('\n');
    }
    store(&attributes_file, &text, content)?;
    Ok(reports)
}

/// Takes back what [`install`] did, and nothing else.
pub fn uninstall(place: &Place, dry_run: bool) -> Result<Vec<Report>, Problems> {
    let git = Git { place };
    let attributes_file = git.attributes_file()?;
    let mut reports = Vec::new();
    let text = read_attributes(&attributes_file)?;
    let (own, others) = divide(&text);
    if !own.is_empty() {
        reports.push(Report {
            file: attributes_file.clone(),
            removed: own,
            added: Vec::new(),
        });
    }
    let listed = git.ask(&["config", git.scope(), "--get-regexp", "^merge\\.ymlio\\."], Some(1))?;
    let settings: Vec<String> = listed
        .iter()
        .flat_map(|list| list.lines())
        .filter_map(|line| line.strip_prefix("merge.ymlio."))
        .map(|line| format!("\t{}", line.replacen(' ', " = ", 1)))
        .collect();
    let has_settings = !settings.is_empty();
    if has_settings {
        let head = ["[merge \"ymlio\"]".to_string()];
        reports.push(Report {
            file: git.settings_file()?,
            removed: head.into_iter().chain(settings).collect(),
            added: Vec::new(),
        });
    }
    if dry_run {
        return Ok(reports);
    }
    // first the files stop asking for ymlio, then git forgets what it is
    if others != text {
        store(&attributes_file, &text, others)?;
    }
    if has_settings {
        git.ask(&["config", git.scope(), "--remove-section", "merge.ymlio"], None)?;
    }
    Ok(reports)
}

/// Writes the attributes. A file without any line goes.
fn store(file: &Path, before: &str, content: String) -> Result<(), Problems> {
    let name = file.file_name().and_then(OsStr::to_str).unwrap_or("attributes");
    let folder = file.parent().unwrap_or(Path::new("."));
    if content.is_empty() {
        let removal = Planned::removal(name).made_from(before);
        write(folder, vec![removal], &Options::default())?;
        return Ok(());
    }
    if !folder.exists() {
        std::fs::create_dir_all(folder)
            .map_err(|error| Problem::new("file-access", format!("{}: {error}", folder.display()), ""))?;
    }
    let made_from = file.exists().then(|| before.as_bytes().to_vec());
    write_file(file, content.into_bytes(), made_from, &Options::default())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_lines_are_found_and_the_others_stay() {
        let text = format!("*.png binary\r\n{FIRST}\n*.yml merge=ymlio\n{LAST}\n*.txt text");
        let (own, others) = divide(&text);
        assert_eq!(own, [FIRST, "*.yml merge=ymlio", LAST]);
        assert_eq!(others, "*.png binary\r\n*.txt text");
        assert_eq!(divide("a\nb"), (vec![], "a\nb".to_string()));
    }

    #[test]
    fn unusual_names_are_written_as_git_reads_them() {
        for (file, expected) in [
            ("a/b.yml", "/a/b.yml"),
            ("my file.yml", "\"/my file.yml\""),
            ("[x]*.yml", "/\\[x]\\*.yml"),
            ("a \"b\".yml", "\"/a \\\"b\\\".yml\""),
        ] {
            assert_eq!(pattern(file), expected);
        }
    }
}
