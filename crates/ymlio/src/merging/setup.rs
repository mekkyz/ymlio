//! Lets git merge YAML and JSON files with ymlio, and takes it back.

use super::Reading;
use super::git::Git;
use crate::files::{Options, Problems, read_file, write_file};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use ymlio_core::{Problem, Result, is_yaml_name};

/// Whatever happens to ymlio, git gets a whole file, and an end with 0 or 1. Without ymlio, a git before 2.44 can join other
/// lines than `git merge`, so its result is always a conflict.
const DRIVER: &str = "if command -v ymlio >/dev/null 2>&1; then ymlio merge -o %A.new --git %O %A %B %L %P %S %X %Y; \
                      code=$?; if [ $code -le 1 ] && mv -f %A.new %A 2>/dev/null; then exit $code; fi; \
                      else echo %P': ymlio is not in PATH, so git merged this file alone' >&2; fi; \
                      set -- -p --marker-size=%L -L ours -L base -L theirs %A %O %B; \
                      git merge-file --diff-algorithm=histogram \"$@\" >%A.new 2>/dev/null; code=$?; \
                      if [ $code -eq 129 ]; then git merge-file \"$@\" >%A.new; code=$?; [ $code -ne 0 ] || code=1; fi; \
                      if [ $code -le 127 ] && mv -f %A.new %A; then [ $code -eq 0 ]; exit; fi; \
                      rm -f %A.new; echo %P': nothing was merged, so the file is still ours' >&2; exit 1";

/// What git merges with ymlio. The lines are in one file for all repositories, so JSON has a driver with a name of its own:
/// without it, its lines do nothing in a repository.
struct Kind {
    driver: &'static str,
    description: &'static str,
    patterns: [&'static str; 2],
    lines: &'static [&'static str],
}

const YAML: Kind = Kind {
    driver: "ymlio",
    description: "merge YAML files entry by entry",
    patterns: ["*.yml", "*.yaml"],
    lines: &["*.yml merge=ymlio", "*.yaml merge=ymlio"],
};

/// The files that a program writes stay with git, also for options such as `-X theirs`.
const JSON: Kind = Kind {
    driver: "ymlio-json",
    description: "merge JSON files entry by entry",
    patterns: ["*.json", "*.jsonc"],
    lines: &[
        "*.json merge=ymlio-json",
        "*.jsonc merge=ymlio-json",
        "package-lock.json !merge",
        "npm-shrinkwrap.json !merge",
        "packages.lock.json !merge",
    ],
};

impl Kind {
    /// A section without a driver stops every merge, so the driver comes first.
    fn settings(&self) -> [(String, String); 3] {
        [("driver", DRIVER), ("name", self.description), ("recursive", "text")]
            .map(|(name, value)| (format!("merge.{}.{name}", self.driver), value.to_string()))
    }
}

fn lines_of(kinds: &[Kind]) -> Vec<&'static str> {
    kinds.iter().flat_map(|kind| kind.lines).copied().collect()
}

const BYTE_ORDER_MARK: &[u8] = "\u{FEFF}".as_bytes();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    Repository,
    /// All repositories of this person.
    Everywhere,
}

impl Scope {
    fn flag(self) -> &'static str {
        match self {
            Scope::Repository => "--local",
            Scope::Everywhere => "--global",
        }
    }
}

/// The lines that change in one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Report {
    pub(crate) file: PathBuf,
    pub(crate) removed: Vec<String>,
    pub(crate) added: Vec<String>,
}

pub(crate) struct Installed {
    /// Empty if it was there already.
    pub(crate) reports: Vec<Report>,
    pub(crate) patterns: Vec<&'static str>,
    /// Patterns for which git does not use ymlio, because another rule wins.
    pub(crate) not_used: Vec<&'static str>,
}

/// Tells git to use ymlio. Nothing changes if git could not use it.
pub(crate) fn install(scope: Scope, with_json: bool, is_trial: bool) -> Result<Installed, Problems> {
    let (kinds, flag) = if with_json {
        (&[YAML, JSON][..], " --json")
    } else {
        (&[YAML][..], "")
    };
    let lines = lines_of(kinds);
    let patterns: Vec<_> = kinds.iter().flat_map(|kind| kind.patterns).collect();
    let git = Git::new()?;
    if scope == Scope::Repository {
        git.ask(&["rev-parse", "--git-dir"])?;
    }
    check_program(&git)?;
    let default = git.ask_list(&["config", "-z", "--show-scope", "--get", "merge.default"])?;
    if let [place, name] = default.as_slice() {
        let message = format!("the setting merge.default is {name}, and ymlio would take its place for YAML files");
        let hint = format!("take the setting out first: git config --{place} --unset merge.default");
        return Err(unchanged(message, hint));
    }
    let personal = git.attributes_file(false)?;
    if scope == Scope::Repository && git.attributes_file(true)? != personal {
        let message = "this repository has its own setting core.attributesFile, so git does not read the file where \
                       ymlio adds its lines";
        let hint = format!(
            "add '{}' to that file, then: ymlio merge --install --global{flag}",
            lines.join("' and '")
        );
        return Err(unchanged(message, hint));
    }
    let Some(attributes) = personal else {
        let message = "the setting core.attributesFile is empty, so git reads no attributes of yours";
        return Err(unchanged(message, "take it out, or name a file there"));
    };
    if !attributes.is_absolute() {
        let message = format!(
            "the setting core.attributesFile is {}, which is another file in each repository",
            attributes.display()
        );
        return Err(unchanged(message, "write it with ~/ in front"));
    }
    let old = read_attributes(&attributes)?;
    let new = with_lines(&old, &lines);
    let mut reports = Vec::new();
    if new != old {
        reports.push(Report {
            file: attributes.clone(),
            removed: Vec::new(),
            added: lines_where(&lines, |line| !has_line(&old, line)),
        });
    }
    let settings = own_settings(&git, scope)?;
    let is_set = |wanted: &(String, String)| {
        let mut same_name = settings.iter().filter(|(name, _)| *name == wanted.0);
        same_name.next() == Some(wanted) && same_name.next().is_none()
    };
    let wanted = kinds.iter().map(Kind::settings);
    let wanted: Vec<_> = wanted.filter(|wanted| !wanted.iter().all(is_set)).flatten().collect();
    if !wanted.is_empty() {
        let is_ours = |setting: &&(String, String)| wanted.iter().any(|(name, _)| *name == setting.0);
        let replaced: Vec<_> = settings.iter().filter(is_ours).cloned().collect();
        reports.push(Report {
            file: settings_file(&git, scope)?,
            removed: shown_settings(&replaced),
            added: shown_settings(&wanted),
        });
    }
    if is_trial {
        return Ok(Installed {
            reports,
            patterns,
            not_used: Vec::new(),
        });
    }
    let set = || -> Result<()> {
        for (name, value) in &wanted {
            change_setting(&git, &[scope.flag(), "--replace-all", name, value])?;
        }
        Ok(())
    };
    store_with(&attributes, &old, new, set)?;
    Ok(Installed {
        reports,
        patterns,
        not_used: not_used(&git, kinds)?,
    })
}

/// The command after which git merges a file with this name with ymlio.
pub(crate) fn install_command(name: &str) -> Option<&'static str> {
    let is_json = JSON
        .patterns
        .iter()
        .any(|pattern| name.ends_with(pattern.trim_start_matches('*')));
    if is_yaml_name(name) {
        Some("ymlio merge --install")
    } else {
        (is_json && Reading::of(name) != Reading::NotAtAll).then_some("ymlio merge --install --json")
    }
}

/// Takes the settings back. The lines go only for all repositories, because others may need them.
pub(crate) fn uninstall(scope: Scope, is_trial: bool) -> Result<Vec<Report>, Problems> {
    let git = Git::new()?;
    if scope == Scope::Repository {
        git.ask(&["rev-parse", "--git-dir"])?;
    }
    let mut reports = Vec::new();
    let settings = own_settings(&git, scope)?;
    if !settings.is_empty() {
        reports.push(Report {
            file: settings_file(&git, scope)?,
            removed: shown_settings(&settings),
            added: Vec::new(),
        });
    }
    let take_out = || -> Result<()> {
        // a section without a driver stops every merge, so the driver goes last
        let names: BTreeSet<_> = settings
            .iter()
            .map(|(name, _)| (name.ends_with(".driver"), name))
            .collect();
        for (_, name) in names {
            // --remove-section would also take the comments up to the next section
            change_setting(&git, &[scope.flag(), "--unset-all", name])?;
        }
        if scope == Scope::Everywhere && !settings.is_empty() {
            remove_empty(&settings_file(&git, scope)?)?;
        }
        Ok(())
    };
    let personal = own_attributes(&git)?.filter(|_| scope == Scope::Everywhere);
    let Some(attributes) = personal else {
        if !is_trial {
            take_out()?;
        }
        return Ok(reports);
    };
    let old = read_attributes(&attributes)?;
    let new = without_lines(&old);
    if new != old {
        reports.push(Report {
            file: attributes.clone(),
            removed: lines_where(&lines_of(&[YAML, JSON]), |line| has_line(&old, line)),
            added: Vec::new(),
        });
    }
    if !is_trial {
        store_with(&attributes, &old, new, take_out)?;
    }
    Ok(reports)
}

/// The file with the attributes of this person, if every repository has the same one.
fn own_attributes(git: &Git) -> Result<Option<PathBuf>> {
    Ok(git.attributes_file(false)?.filter(|file| file.is_absolute()))
}

/// The file that still has lines of ymlio.
pub(crate) fn file_with_lines() -> Result<Option<PathBuf>> {
    let Some(file) = own_attributes(&Git::new()?)? else {
        return Ok(None);
    };
    let text = read_attributes(&file)?;
    Ok((without_lines(&text) != text).then_some(file))
}

fn change_setting(git: &Git, arguments: &[&str]) -> Result<()> {
    let arguments: Vec<_> = ["config"].iter().chain(arguments).copied().collect();
    let done = git.ask(&arguments)?;
    done.map(drop)
        .ok_or_else(|| Problem::new("git-failed", "git did not change its settings", ""))
}

/// True if git still finds the driver, for example in the settings for all repositories.
pub(crate) fn is_installed() -> Result<bool> {
    let git = Git::new()?;
    Ok(!git
        .ask_list(&["config", "-z", "--get-regexp", r"^merge\.ymlio(-json)?\.driver$"])?
        .is_empty())
}

fn unchanged(message: impl Into<String>, hint: impl Into<String>) -> Problems {
    let message = format!("{}, nothing was changed", message.into());
    Problem::new("not-possible", message, hint).into()
}

/// Lets git start ymlio, as it does for a merge.
fn check_program(git: &Git) -> Result<(), Problems> {
    let mut command = git.command();
    command.args(["-c", "alias.ymlio-version=!ymlio --version", "ymlio-version"]);
    let output = super::git::output_of(command)?;
    // git itself has a problem, such as a mistake in its settings
    if output.status.code() == Some(128) {
        return Err(super::git::explain(&output).into());
    }
    let version = env!("CARGO_PKG_VERSION");
    if output.stdout.trim_ascii_end() == format!("ymlio version {version}").as_bytes() {
        return Ok(());
    }
    let own = std::env::current_exe().ok();
    let folder = own.as_deref().and_then(Path::parent).unwrap_or(Path::new("its folder"));
    if output.stdout.is_empty() {
        let hint = format!("put {} into PATH and run this again", folder.display());
        return Err(unchanged("git cannot start ymlio, because it is not in PATH", hint));
    }
    let hint = format!(
        "put {} in front of the other folders in PATH and run this again",
        folder.display()
    );
    let message = format!("git starts another ymlio than this one, which is version {version}");
    Err(unchanged(message, hint))
}

/// Asks git which files it merges with ymlio now. Outside of a repository nobody can say.
fn not_used(git: &Git, kinds: &[Kind]) -> Result<Vec<&'static str>> {
    let top = git.ask_path(&["rev-parse", "--show-toplevel"]).ok().flatten();
    let Some(top) = top.as_deref().and_then(Path::to_str) else {
        return Ok(Vec::new());
    };
    let mut patterns = Vec::new();
    for kind in kinds {
        for pattern in kind.patterns {
            let name = pattern.replace('*', "ymlio-new-file");
            let answer = git.ask_list(&["-C", top, "check-attr", "-z", "merge", "--", &name])?;
            if answer.last().is_none_or(|value| value != kind.driver) {
                patterns.push(pattern);
            }
        }
    }
    Ok(patterns)
}

fn settings_file(git: &Git, scope: Scope) -> Result<PathBuf> {
    match scope {
        Scope::Repository => Ok(git
            .ask_path(&["rev-parse", "--git-path", "config"])?
            .unwrap_or_default()),
        Scope::Everywhere => git.personal_settings(),
    }
}

/// Everything in the sections of ymlio, with the names in small letters as git gives them.
fn own_settings(git: &Git, scope: Scope) -> Result<Vec<(String, String)>> {
    let found = git.ask_list(&["config", scope.flag(), "-z", "--get-regexp", r"^merge\.ymlio(-json)?\."])?;
    let settings = found.iter().map(|setting| {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
        (key.to_string(), value.to_string())
    });
    Ok(settings.collect())
}

fn shown_settings(settings: &[(String, String)]) -> Vec<String> {
    let mut lines = Vec::new();
    for driver in [YAML.driver, JSON.driver] {
        let in_section = |(key, value): &(String, String)| {
            let name = key.strip_prefix(&format!("merge.{driver}."))?;
            Some(format!("    {name} = {}", quoted(value)))
        };
        let found: Vec<_> = settings.iter().filter_map(in_section).collect();
        lines.extend((!found.is_empty()).then(|| format!("[merge \"{driver}\"]")));
        lines.extend(found);
    }
    lines
}

/// As git writes it into its file, so that the line can be copied.
fn quoted(value: &str) -> String {
    let escaped = value
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace('\n', r"\n")
        .replace('\t', r"\t");
    if value.contains([';', '#']) || value.trim() != value {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

fn read_attributes(file: &Path) -> Result<Vec<u8>> {
    if file.exists() { read_file(file) } else { Ok(Vec::new()) }
}

fn lines_where(lines: &[&str], is_wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let lines = lines.iter().filter(|line| is_wanted(line));
    lines.map(ToString::to_string).collect()
}

fn is_line(found: &[u8], line: &str) -> bool {
    found.trim_ascii() == line.as_bytes()
}

fn has_line(text: &[u8], line: &str) -> bool {
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    text.split(|byte| *byte == b'\n').any(|found| is_line(found, line))
}

/// The lines come first, so that every other rule wins.
fn with_lines(old: &[u8], lines: &[&str]) -> Vec<u8> {
    let (mark, rest) = match old.strip_prefix(BYTE_ORDER_MARK) {
        Some(rest) => (BYTE_ORDER_MARK, rest),
        None => (&[][..], old),
    };
    let mut new = mark.to_vec();
    for line in lines.iter().filter(|line| !has_line(old, line)) {
        new.extend_from_slice(line.as_bytes());
        new.push(b'\n');
    }
    new.extend_from_slice(rest);
    new
}

fn without_lines(old: &[u8]) -> Vec<u8> {
    let (mark, rest) = match old.strip_prefix(BYTE_ORDER_MARK) {
        Some(rest) => (BYTE_ORDER_MARK, rest),
        None => (&[][..], old),
    };
    let own = lines_of(&[YAML, JSON]);
    let lines = rest.split_inclusive(|byte| *byte == b'\n');
    let kept = lines.filter(|found| !own.iter().any(|line| is_line(found, line)));
    [mark, &kept.collect::<Vec<_>>().concat()].concat()
}

fn store(file: &Path, before: &[u8], content: Vec<u8>) -> Result<(), Problems> {
    let folder = file.parent().unwrap_or(Path::new("."));
    if !folder.exists() {
        std::fs::create_dir_all(folder)
            .map_err(|error| Problem::new("file-access", format!("{}: {error}", folder.display()), ""))?;
    }
    let made_from = file.exists().then(|| before.to_vec());
    write_file(file, content, made_from, &Options::default())?;
    Ok(remove_empty(file)?)
}

/// Changes the file, and puts it back if the next step fails.
fn store_with(file: &Path, old: &[u8], new: Vec<u8>, next: impl FnOnce() -> Result<()>) -> Result<(), Problems> {
    let is_same = new == old;
    if !is_same {
        store(file, old, new.clone())?;
    }
    let done = next();
    if done.is_err() && !is_same {
        store(file, &new, old.to_vec())?;
    }
    Ok(done?)
}

/// A file that has nothing any more goes, but not a link.
fn remove_empty(file: &Path) -> Result<()> {
    let is_empty = std::fs::symlink_metadata(file).is_ok_and(|found| found.is_file() && found.len() == 0);
    if is_empty {
        std::fs::remove_file(file)
            .map_err(|error| Problem::new("file-access", format!("{}: {error}", file.display()), ""))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_come_first_and_go_again() {
        let own = "*.yml merge=ymlio\n*.yaml merge=ymlio\n";
        for (old, new) in [
            ("", own.to_string()),
            ("* text=auto\n", format!("{own}* text=auto\n")),
            ("*.md diff", format!("{own}*.md diff")),
            ("\u{FEFF}*.yml -merge\r\n", format!("\u{FEFF}{own}*.yml -merge\r\n")),
        ] {
            let found = with_lines(old.as_bytes(), YAML.lines);
            assert_eq!(String::from_utf8_lossy(&found), new);
            assert_eq!(with_lines(&found, YAML.lines), found);
            for lines in [YAML.lines, JSON.lines] {
                let found = with_lines(&found, lines);
                assert_eq!(String::from_utf8_lossy(&without_lines(&found)), old);
            }
        }
        let moved = "*.yml -merge\n  *.yml merge=ymlio\r\n";
        assert_eq!(
            with_lines(moved.as_bytes(), YAML.lines),
            format!("*.yaml merge=ymlio\n{moved}").into_bytes()
        );
        assert_eq!(without_lines(moved.as_bytes()), b"*.yml -merge\n");
    }
}
