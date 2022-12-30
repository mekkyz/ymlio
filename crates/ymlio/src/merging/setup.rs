//! Tells git to use ymlio for YAML files, and takes it back. Only on demand, and every changed line is reported.

use super::attributes::{block, divide, known_macros, line_for_file, rules};
use super::git::{Git, Probe, in_path, to_path};
use crate::files::{Options, Planned, Problems, write, write_file};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use ymlio_core::{Problem, Result};

/// ymlio writes its result beside our version, which stays as it is until then. Only a whole result takes its place.
/// However ymlio ends, git merges the lines itself if there is none, and every conflict ends with 1.
const DRIVER: &str = "ymlio merge -o %A.new --git %O %A %B %L %P %X %Y; code=$?; if [ $code -le 1 ] && mv -f %A.new %A \
                      2>/dev/null; then exit $code; fi; rm -f %A.new; git merge-file --marker-size=%L -L ours -L base -L \
                      theirs %A %O %B || exit 1";
const NAME: &str = "merge YAML files entry by entry";
const SETTINGS: [(&str, &str); 2] = [("merge.ymlio.name", NAME), ("merge.ymlio.driver", DRIVER)];

/// Names that stand for all new files.
const NEW_FILES: [&str; 2] = ["ymlio-new-file.yml", "ymlio-new-file.yaml"];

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

/// What [`install`] did, and what git makes of it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Installed {
    /// The files that change. Nothing if all of it was there already.
    pub reports: Vec<Report>,
    /// Rules about merging that were copied, because git looks at this place first.
    pub copied: Vec<String>,
    /// The patterns of `*.yml` and `*.yaml` where git uses ymlio for new files.
    pub used_for: Vec<&'static str>,
}

fn shown(lines: &[Vec<u8>]) -> Vec<String> {
    let lines = lines.iter().map(|line| String::from_utf8_lossy(line).into_owned());
    lines.collect()
}

fn read_attributes(file: &Path) -> Result<Vec<u8>> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(Problem::new("file-access", format!("{}: {error}", file.display()), "")),
    }
}

/// git finds its programs in the path, so ymlio has to be there, and it has to be this one.
fn check_path() -> Result<()> {
    let own = std::env::current_exe().and_then(|file| file.canonicalize()).ok();
    let folder = own
        .as_deref()
        .and_then(Path::parent)
        .unwrap_or(Path::new("the folder of ymlio"));
    let again = format!(
        "put {} into PATH, in front of the others, and run this again",
        folder.display()
    );
    let Some(found) = in_path("ymlio") else {
        let message = "there is no ymlio in PATH, so git cannot start it, nothing was changed";
        return Err(Problem::new("not-in-path", message, again));
    };
    if found.canonicalize().ok() == own {
        return Ok(());
    }
    // it can be a small program that starts this one
    let version = Command::new(&found).arg("--version").stdin(Stdio::null()).output();
    let expected = format!("ymlio version {}\n", env!("CARGO_PKG_VERSION"));
    if version.is_ok_and(|output| output.status.success() && output.stdout == expected.as_bytes()) {
        return Ok(());
    }
    let message = format!(
        "the ymlio that git finds in PATH is another one, {}, so nothing was changed",
        found.display()
    );
    Err(Problem::new("not-in-path", message, again))
}

/// The lines for a repository. The rules of the project and of the person are copied into them, because git looks at this
/// file first.
fn lines_for_repository(git: &Git, others: &[u8]) -> Result<(Vec<Vec<u8>>, Vec<String>)> {
    let Some(top) = git.top()? else {
        return Ok((block(&[]), Vec::new()));
    };
    let personal = git.personal_attributes()?;
    let personal_text = personal
        .as_deref()
        .map(read_attributes)
        .transpose()?
        .unwrap_or_default();
    let (_, personal_lines) = divide(&personal_text);
    let mut macros = known_macros();
    let mut found = rules(&personal_lines, b"", &mut macros);
    let mut files = Git::files(&top, &[".gitattributes", "*/.gitattributes"])?;
    files.push(b".gitattributes".to_vec());
    files.sort_by_key(|file| (file.iter().filter(|byte| **byte == b'/').count(), file.clone()));
    files.dedup();
    for file in files {
        let text = read_attributes(&top.join(to_path(&file)))?;
        let folder = file.strip_suffix(b".gitattributes").unwrap_or_default();
        let folder = folder.strip_suffix(b"/").unwrap_or(folder);
        found.extend(rules(&text, folder, &mut macros));
    }
    let lines = block(&found);
    let copied = found.iter().map(|rule| rule.line.clone()).collect::<Vec<_>>();
    // every file that is there has to be merged as before, or with ymlio
    let names = Git::files(&top, &["*.yml", "*.yaml"])?;
    let values = |strongest: &[u8]| git.merges_of(&top, strongest, &personal_text, &names);
    let before = values(others)?;
    let after = values(&content(&lines, others))?;
    let is_wrong = |before: &[u8], after: &[u8]| match before {
        b"!merge" => after != b"merge=ymlio" && after != b"!merge",
        _ => before != after,
    };
    let wrong = names.iter().zip(before.iter().zip(&after));
    let wrong = wrong.filter(|(_, (before, after))| is_wrong(before, after));
    let special = wrong.map(|(name, (before, _))| match before.as_slice() {
        b"!merge" => line_for_file(name, b"merge=ymlio"),
        value => line_for_file(name, value),
    });
    let mut lines = lines;
    let last = lines.pop();
    lines.extend(special);
    lines.extend(last);
    Ok((lines, shown(&copied)))
}

/// The block of ymlio in front of everything else, so that the lines of the person win.
fn content(lines: &[Vec<u8>], others: &[u8]) -> Vec<u8> {
    let own = lines.iter().flat_map(|line| [line.as_slice(), b"\n"]);
    let mut content: Vec<u8> = own.flatten().copied().collect();
    content.extend_from_slice(others);
    content
}

/// The settings with their old values, if one of them is another one.
fn settings_report(git: &Git) -> Result<Option<Report>> {
    let mut old = Vec::new();
    for (key, _) in SETTINGS {
        old.push(git.own_values(key)?);
    }
    if old.iter().zip(SETTINGS).all(|(old, (_, new))| *old == [new]) {
        return Ok(None);
    }
    let lines = |values: Vec<(&str, String)>| -> Vec<String> {
        let head = (!values.is_empty()).then(|| "[merge \"ymlio\"]".to_string());
        let lines = values
            .into_iter()
            .map(|(key, value)| format!("\t{} = {value}", key.rsplit('.').next().unwrap_or(key)));
        head.into_iter().chain(lines).collect()
    };
    let old = SETTINGS.iter().zip(old);
    let old = old.flat_map(|((key, _), values)| values.into_iter().map(move |value| (*key, value)));
    Ok(Some(Report {
        file: git.settings_file()?,
        removed: lines(old.collect()),
        added: lines(SETTINGS.map(|(key, value)| (key, value.to_string())).to_vec()),
    }))
}

/// Sets ymlio up as the merge for `*.yml` and `*.yaml`. The reports name every line that changes. Nothing is changed if
/// git could not use it.
pub fn install(place: &Place, dry_run: bool) -> Result<Installed, Problems> {
    let probe = Probe::new()?;
    let git = Git { place, probe: &probe };
    let file = git.attributes_file()?;
    let settings = settings_report(&git)?;
    check_path()?;
    let text = read_attributes(&file)?;
    let (before, others) = divide(&text);
    let (lines, copied) = match place {
        Place::Repository(_) => lines_for_repository(&git, &others)?,
        Place::Everywhere => (block(&[]), Vec::new()),
    };
    let new = content(&lines, &others);
    let names = NEW_FILES.map(|name| name.as_bytes().to_vec());
    let values = match place {
        Place::Repository(_) => {
            let top = git.top()?.unwrap_or_else(|| probe.empty_folder());
            let personal = git.personal_attributes()?;
            let personal = personal
                .as_deref()
                .map(read_attributes)
                .transpose()?
                .unwrap_or_default();
            git.merges_of(&top, &new, &personal, &names)?
        }
        Place::Everywhere => git.merges_of(&probe.empty_folder(), b"", &new, &names)?,
    };
    let used = ["*.yml", "*.yaml"].into_iter().zip(values);
    let mut installed = Installed {
        reports: settings.iter().cloned().collect(),
        copied,
        used_for: used
            .filter(|(_, value)| value == b"merge=ymlio")
            .map(|(pattern, _)| pattern)
            .collect(),
    };
    if new != text {
        installed.reports.push(Report {
            file: file.clone(),
            removed: shown(&before),
            added: shown(&lines),
        });
    }
    if dry_run {
        return Ok(installed);
    }
    // these lines do nothing without the settings, so they come first
    if new != text {
        store(&file, &text, new.clone()).map_err(|problems| not_writable(problems, place, &file))?;
    }
    if settings.is_some() {
        for (key, value) in SETTINGS {
            if let Err(problem) = change(&git, &["--replace-all", key, value]) {
                if new != text {
                    store(&file, &new, text)?;
                }
                return Err(problem.into());
            }
        }
    }
    check_use(&git, &installed)?;
    Ok(installed)
}

/// Changes the settings. Another git can hold them for a moment.
fn change(git: &Git, arguments: &[&str]) -> Result<()> {
    const TRIES: usize = 40;
    let arguments: Vec<&str> = ["config", git.scope()]
        .into_iter()
        .chain(arguments.iter().copied())
        .collect();
    for _ in 1..TRIES {
        match git.ask(&arguments, None) {
            Err(problem) if problem.message.contains("could not lock") => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            answer => return answer.map(|_| ()),
        }
    }
    git.ask(&arguments, None).map(|_| ())
}

/// The settings of the whole computer can name a file that nobody but its owner may change.
fn not_writable(problems: Problems, place: &Place, file: &Path) -> Problems {
    if *place != Place::Everywhere {
        return problems;
    }
    let reason = problems
        .0
        .first()
        .map(|problem| problem.message.clone())
        .unwrap_or_default();
    let message = format!(
        "git reads the rules for all repositories from {}, but {reason}",
        file.display()
    );
    let hint = "name a file of your own with 'git config --global core.attributesFile FILE', and run this again";
    Problem::new("file-access", message, hint).into()
}

/// Asks git itself whether it uses ymlio now.
fn check_use(git: &Git, installed: &Installed) -> Result<()> {
    if git.value("merge.ymlio.driver")?.as_deref() != Some(DRIVER) {
        let hint = "'git config --show-origin --get-all merge.ymlio.driver' shows where it comes from";
        let message =
            "the settings are written, but another setting merge.ymlio.driver wins, so git does not use this one";
        return Err(Problem::new("not-used", message, hint));
    }
    let top = match git.place {
        Place::Everywhere => return Ok(()),
        Place::Repository(folder) => git.top()?.unwrap_or_else(|| folder.clone()),
    };
    let used = git.merges_now(&top, &NEW_FILES)?;
    let used = used.iter().filter(|value| *value == b"ymlio").count();
    if used == installed.used_for.len() {
        return Ok(());
    }
    let hint = format!("'git check-attr merge {}' shows what git does", NEW_FILES[0]);
    let message = "the settings are written, but git does not use them, because it finds other attributes";
    Err(Problem::new("not-used", message, hint))
}

/// Takes back what [`install`] did, and nothing else.
pub fn uninstall(place: &Place, dry_run: bool) -> Result<Vec<Report>, Problems> {
    let probe = Probe::new()?;
    let git = Git { place, probe: &probe };
    let file = git.attributes_file()?;
    let text = read_attributes(&file)?;
    let (own, others) = divide(&text);
    let mut reports = Vec::new();
    if !own.is_empty() {
        reports.push(Report {
            file: file.clone(),
            removed: shown(&own),
            added: Vec::new(),
        });
    }
    let mut removed = Vec::new();
    for (key, _) in SETTINGS {
        let name = key.rsplit('.').next().unwrap_or(key);
        let values = git.own_values(key)?.into_iter();
        removed.extend(values.map(|value| format!("\t{name} = {value}")));
    }
    let all = git.ask(
        &["config", git.scope(), "-z", "--get-regexp", "^merge\\.ymlio\\."],
        Some(1),
    )?;
    let all = all
        .unwrap_or_default()
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .count();
    let is_whole = all == removed.len();
    let has_settings = !removed.is_empty();
    if has_settings {
        if is_whole {
            removed.insert(0, "[merge \"ymlio\"]".to_string());
        }
        reports.push(Report {
            file: git.settings_file()?,
            removed,
            added: Vec::new(),
        });
    }
    if dry_run {
        return Ok(reports);
    }
    // first the files stop asking for ymlio, then git forgets what it is
    if others != text {
        store(&file, &text, others)?;
    }
    if has_settings && is_whole {
        change(&git, &["--remove-section", "merge.ymlio"])?;
    } else if has_settings {
        for (key, _) in SETTINGS {
            if !git.own_values(key)?.is_empty() {
                change(&git, &["--unset-all", key])?;
            }
        }
    }
    Ok(reports)
}

/// Writes the attributes. A file without any line goes.
fn store(file: &Path, before: &[u8], content: Vec<u8>) -> Result<(), Problems> {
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
    let made_from = file.exists().then(|| before.to_vec());
    write_file(file, content, made_from, &Options::default())?;
    Ok(())
}
