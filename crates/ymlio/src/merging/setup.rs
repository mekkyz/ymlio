//! Lets git merge YAML files with ymlio, and takes it back.

use super::git::Git;
use crate::files::{Options, Problems, read_file, write_file};
use std::path::{Path, PathBuf};
use ymlio_core::{Problem, Result};

/// Whatever happens to ymlio, git gets a whole file, and an end with 0 or 1. Without the algorithm of `git merge`, which
/// `git merge-file` knows since 2.44, it could join other lines.
const DRIVER: &str = "if command -v ymlio >/dev/null 2>&1; then ymlio merge -o %A.new --git %O %A %B %L %P %S %X %Y; \
                      code=$?; if [ $code -le 1 ] && mv -f %A.new %A 2>/dev/null; then exit $code; fi; rm -f %A.new; \
                      fi; set -- --marker-size=%L -L ours -L base -L theirs %A %O %B; \
                      git merge-file --diff-algorithm=histogram \"$@\" 2>/dev/null; code=$?; \
                      if [ $code -eq 129 ]; then git merge-file \"$@\"; code=$?; fi; [ $code -eq 0 ] || exit 1";

/// A section without a driver stops every merge, so the driver comes first.
const SETTINGS: [(&str, &str); 3] = [
    ("driver", DRIVER),
    ("name", "merge YAML files entry by entry"),
    ("recursive", "text"),
];
const SECTION: &str = "merge.ymlio";

/// Without a driver they do nothing.
const LINES: [&str; 2] = ["*.yml merge=ymlio", "*.yaml merge=ymlio"];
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
    /// Patterns for which git does not use ymlio, because another rule wins.
    pub(crate) not_used: Vec<&'static str>,
}

/// Tells git to use ymlio. Nothing changes if git could not use it.
pub(crate) fn install(scope: Scope, is_trial: bool) -> Result<Installed, Problems> {
    let git = Git::new()?;
    if scope == Scope::Repository {
        git.ask(&["rev-parse", "--git-dir"])?;
    }
    check_program(&git)?;
    if let Some(name) = git.ask_list(&["config", "-z", "--get", "merge.default"])?.first() {
        let message = format!("the setting merge.default is {name}, and ymlio would take its place for YAML files");
        return Err(unchanged(
            message,
            "take the setting out first: git config --unset merge.default",
        ));
    }
    let personal = git.attributes_file(false)?;
    if scope == Scope::Repository && git.attributes_file(true)? != personal {
        let message = "this repository has its own setting core.attributesFile, so git does not read the file where \
                       ymlio adds its lines";
        let hint = format!(
            "add '{}' and '{}' to that file, and set merge.ymlio.driver",
            LINES[0], LINES[1]
        );
        return Err(unchanged(message, hint));
    }
    let Some(attributes) = personal else {
        let message = "the setting core.attributesFile is empty, so git reads no attributes of yours";
        return Err(unchanged(message, "take it out, or name a file there"));
    };
    let old = read_attributes(&attributes)?;
    let new = with_lines(&old);
    let mut reports = Vec::new();
    if new != old {
        reports.push(Report {
            file: attributes.clone(),
            removed: Vec::new(),
            added: lines_where(|line| !has_line(&old, line)),
        });
    }
    let settings = own_settings(&git, scope)?;
    let wanted = SETTINGS.map(|(name, value)| (name.to_string(), value.to_string()));
    let is_set = wanted.iter().all(|wanted| {
        let mut same_name = settings.iter().filter(|(name, _)| *name == wanted.0);
        same_name.next() == Some(wanted) && same_name.next().is_none()
    });
    if !is_set {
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
            not_used: Vec::new(),
        });
    }
    if new != old {
        store(&attributes, &old, new)?;
    }
    if !is_set {
        for (name, value) in SETTINGS {
            let key = format!("{SECTION}.{name}");
            git.ask(&["config", scope.flag(), "--replace-all", &key, value])?
                .ok_or_else(|| Problem::new("git-failed", format!("git did not take the setting {key}"), ""))?;
        }
    }
    Ok(Installed {
        reports,
        not_used: not_used(&git)?,
    })
}

/// Takes the settings back. The two lines go only for all repositories, because others may need them.
pub(crate) fn uninstall(scope: Scope, is_trial: bool) -> Result<Vec<Report>, Problems> {
    let git = Git::new()?;
    if scope == Scope::Repository {
        git.ask(&["rev-parse", "--git-dir"])?;
    }
    let mut reports = Vec::new();
    let settings = own_settings(&git, scope)?;
    if !settings.is_empty() {
        let file = settings_file(&git, scope)?;
        reports.push(Report {
            file: file.clone(),
            removed: shown_settings(&settings),
            added: Vec::new(),
        });
        if !is_trial {
            git.ask(&["config", scope.flag(), "--remove-section", SECTION])?;
            if scope == Scope::Everywhere {
                remove_empty(&file)?;
            }
        }
    }
    let personal = git.attributes_file(false)?.filter(|_| scope == Scope::Everywhere);
    if let Some(attributes) = personal {
        let old = read_attributes(&attributes)?;
        let new = without_lines(&old);
        if new != old {
            reports.push(Report {
                file: attributes.clone(),
                removed: lines_where(|line| has_line(&old, line)),
                added: Vec::new(),
            });
            if !is_trial {
                store(&attributes, &old, new)?;
            }
        }
    }
    Ok(reports)
}

/// True if git still finds the driver, for example in the settings for all repositories.
pub(crate) fn is_installed() -> Result<bool> {
    let git = Git::new()?;
    Ok(!git
        .ask_list(&["config", "-z", "--get", "merge.ymlio.driver"])?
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
fn not_used(git: &Git) -> Result<Vec<&'static str>> {
    let top = git.ask_path(&["rev-parse", "--show-toplevel"]).ok().flatten();
    let Some(top) = top.as_deref().and_then(Path::to_str) else {
        return Ok(Vec::new());
    };
    let mut patterns = Vec::new();
    for (pattern, name) in [("*.yml", "ymlio-new-file.yml"), ("*.yaml", "ymlio-new-file.yaml")] {
        let answer = git.ask_list(&["-C", top, "check-attr", "-z", "merge", "--", name])?;
        if answer.last().is_none_or(|value| value != "ymlio") {
            patterns.push(pattern);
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

/// Everything in the section of ymlio, with the names in small letters as git gives them.
fn own_settings(git: &Git, scope: Scope) -> Result<Vec<(String, String)>> {
    let found = git.ask_list(&["config", scope.flag(), "-z", "--get-regexp", r"^merge\.ymlio\."])?;
    let settings = found.iter().map(|setting| {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
        let name = key.strip_prefix("merge.ymlio.").unwrap_or(key);
        (name.to_string(), value.to_string())
    });
    Ok(settings.collect())
}

fn shown_settings(settings: &[(String, String)]) -> Vec<String> {
    let head = (!settings.is_empty()).then(|| "[merge \"ymlio\"]".to_string());
    let lines = settings.iter().map(|(name, value)| format!("    {name} = {value}"));
    head.into_iter().chain(lines).collect()
}

fn read_attributes(file: &Path) -> Result<Vec<u8>> {
    if file.exists() { read_file(file) } else { Ok(Vec::new()) }
}

fn lines_where(is_wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let lines = LINES.iter().filter(|line| is_wanted(line));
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
fn with_lines(old: &[u8]) -> Vec<u8> {
    let (mark, rest) = match old.strip_prefix(BYTE_ORDER_MARK) {
        Some(rest) => (BYTE_ORDER_MARK, rest),
        None => (&[][..], old),
    };
    let mut new = mark.to_vec();
    for line in LINES.iter().filter(|line| !has_line(old, line)) {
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
    let lines = rest.split_inclusive(|byte| *byte == b'\n');
    let kept = lines.filter(|found| !LINES.iter().any(|line| is_line(found, line)));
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
            let found = with_lines(old.as_bytes());
            assert_eq!(String::from_utf8_lossy(&found), new);
            assert_eq!(with_lines(&found), found);
            assert_eq!(String::from_utf8_lossy(&without_lines(&found)), old);
        }
        let moved = "*.yml -merge\n  *.yml merge=ymlio\r\n";
        assert_eq!(
            with_lines(moved.as_bytes()),
            format!("*.yaml merge=ymlio\n{moved}").into_bytes()
        );
        assert_eq!(without_lines(moved.as_bytes()), b"*.yml -merge\n");
    }
}
