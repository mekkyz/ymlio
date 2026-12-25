//! The folder of a test suite that other people wrote.

use std::path::PathBuf;

/// `None` if nobody has named it. In GitHub that is an error, because nobody would see that the test did nothing.
pub(crate) fn folder(variable: &str) -> Option<PathBuf> {
    let folder = std::env::var_os(variable).map(PathBuf::from);
    if folder.is_none() {
        let message = format!("left out, because {variable} names no folder");
        assert!(std::env::var_os("GITHUB_ACTIONS").is_none(), "{message}");
        eprintln!("{message}");
    }
    folder
}
