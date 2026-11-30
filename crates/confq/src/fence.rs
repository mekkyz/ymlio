//! Keeps the calls of `confq mcp` in the folder that the user has named, also through links and `..`.

use std::io::{Error, Result};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

const OUTSIDE: &str = "it is outside of the folder that confq mcp was started with";
const OF_GIT: &str = "confq mcp changes nothing in the folder .git, because git runs commands from there";

/// The real path of the folder. Without one, everything is as in a terminal.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// From now on, nothing outside of the current folder is read or written.
pub(crate) fn close() -> Result<()> {
    let folder = std::fs::canonicalize(".")?;
    // a second call would name the same folder
    let _ = FOLDER.set(folder);
    Ok(())
}

pub(crate) fn is_closed() -> bool {
    FOLDER.get().is_some()
}

/// An error for a place outside. It does not say if something is there.
pub(crate) fn check(place: &Path) -> Result<()> {
    match FOLDER.get() {
        Some(folder) if !is_below(folder, place) => Err(Error::other(OUTSIDE)),
        _ => Ok(()),
    }
}

pub(crate) fn is_open(place: &Path) -> bool {
    check(place).is_ok()
}

/// The same for a file that will be written.
pub(crate) fn check_writing(place: &Path) -> Result<()> {
    check(place)?;
    let Some(folder) = FOLDER.get() else {
        return Ok(());
    };
    let real = real_place(place).unwrap_or_default();
    let below = real.strip_prefix(folder).unwrap_or(&real);
    let is_of_git = |part: Component| part.as_os_str().eq_ignore_ascii_case(".git");
    if below.components().any(is_of_git) {
        return Err(Error::other(OF_GIT));
    }
    Ok(())
}

fn is_below(folder: &Path, place: &Path) -> bool {
    real_place(place).is_some_and(|real| real.starts_with(folder))
}

/// Without links, also if the last parts of the path are not there. `None` if `..` follows such a part.
fn real_place(place: &Path) -> Option<PathBuf> {
    let place = if place.as_os_str().is_empty() {
        Path::new(".")
    } else {
        place
    };
    let whole = std::path::absolute(place).ok()?;
    let there = whole
        .ancestors()
        .find_map(|part| Some((part, std::fs::canonicalize(part).ok()?)));
    let (there, real) = there?;
    let rest = whole.strip_prefix(there).ok()?;
    // a link that leads to nothing is there without a real place
    let is_link = rest
        .components()
        .next()
        .is_some_and(|name| there.join(name).is_symlink());
    let is_plain = rest.components().all(|part| matches!(part, Component::Normal(_)));
    (is_plain && !is_link).then(|| real.join(rest))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn links_and_dots_do_not_lead_out() {
        let around = std::env::temp_dir().join(format!("confq-fence-{}", std::process::id()));
        let folder = around.join("in");
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::create_dir_all(around.join("in-too")).unwrap();
        fs::write(around.join("out.yml"), "a: 1\n").unwrap();
        fs::write(folder.join("a.yml"), "a: 1\n").unwrap();
        symlink("../out.yml", folder.join("link.yml")).unwrap();
        symlink("..", folder.join("up")).unwrap();
        symlink("../nothing.yml", folder.join("dead.yml")).unwrap();
        symlink("sub", folder.join("inner")).unwrap();
        let real = fs::canonicalize(&folder).unwrap();
        let is_inside = |name: &str| is_below(&real, &folder.join(name));
        for name in [
            "a.yml",
            "",
            ".",
            "new.yml",
            "sub/../a.yml",
            "inner/x/y.yml",
            "up/in/a.yml",
            "../in/a.yml",
        ] {
            assert!(is_inside(name), "{name}");
        }
        for name in [
            "..",
            "../out.yml",
            "../in-too/a.yml",
            "link.yml",
            "up/out.yml",
            "up/no.yml",
            "dead.yml",
            "nothing/../../out.yml",
            "/",
            "/etc/passwd",
        ] {
            assert!(!is_inside(name), "{name}");
        }
        fs::remove_dir_all(around).unwrap();
    }
}
