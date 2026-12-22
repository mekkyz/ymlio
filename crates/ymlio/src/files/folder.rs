//! An open folder with the same functions on every system.

#[cfg(unix)]
#[path = "folder/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "folder/windows.rs"]
mod system;

#[cfg(all(test, unix))]
pub(crate) use system::tests::WITHOUT_LINKS;
pub(crate) use system::{Folder, check_writable, has_same_owner, is_in_the_way, set_owner_and_mode};

/// What a name leads to, a link is not followed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Found {
    pub(crate) kind: Kind,
    /// Always 644 on Windows.
    pub(crate) mode: u32,
    pub(crate) owner: Owner,
    /// True for a file with hard links.
    pub(crate) has_other_names: bool,
    pub(crate) is_read_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    File,
    Folder,
    Link,
    /// A device, a pipe or a socket.
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Owner {
    pub(crate) user: u32,
    pub(crate) group: u32,
}
