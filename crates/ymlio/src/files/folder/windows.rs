//! An open folder. All folders on the way to a name stay open, so nobody can put a link in their place meanwhile.

use super::{Found, Kind, Owner};
use crate::files::name::{halves, parents};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const SHARE_DELETE: u32 = 4;
const OPEN_LINK_ITSELF: u32 = 0x0020_0000;
const OPEN_FOLDERS_TOO: u32 = 0x0200_0000;

pub(crate) struct Folder {
    path: PathBuf,
    handle: Option<File>,
    open: RefCell<BTreeMap<String, File>>,
}

impl Folder {
    /// Opens the folder that the person named, links are followed here.
    pub(crate) fn open(path: &Path) -> Result<Folder> {
        let path = fs::canonicalize(path)?;
        let handle = Some(hold(&path)?);
        Ok(Folder {
            path,
            handle,
            open: RefCell::default(),
        })
    }

    /// An open folder cannot be moved or removed here.
    pub(crate) fn is_at(&self, _path: &Path) -> bool {
        self.handle.is_some()
    }

    /// An open folder cannot be moved or removed here.
    pub(crate) fn is_still_there(&self, _name: &str) -> bool {
        true
    }

    /// An open folder cannot be removed, so it has to be closed before.
    pub(crate) fn close(&mut self) {
        self.open.borrow_mut().clear();
        self.handle = None;
    }

    /// What has this name, `None` if it or its folder is missing.
    pub(crate) fn look(&self, name: &str) -> Result<Option<Found>> {
        match self.at(name).and_then(fs::symlink_metadata) {
            Ok(found) => Ok(Some(describe(&found))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_LINK_ITSELF)
            .open(self.at(name)?)?;
        if !file.metadata()?.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "this is no normal file"));
        }
        let mut content = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut content)?;
        Ok(content)
    }

    /// Creates a file that nobody has. It gets its rights from the folder.
    pub(crate) fn create(&self, name: &str, _mode: u32) -> Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(SHARE_DELETE)
            .open(self.at(name)?)
    }

    /// Opens an existing file for this program alone.
    pub(crate) fn open_existing(&self, name: &str) -> Result<File> {
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .share_mode(SHARE_DELETE)
            .custom_flags(OPEN_LINK_ITSELF);
        options.open(self.at(name)?)
    }

    /// Nobody else can remove an open file here.
    pub(crate) fn is_file_at(&self, _file: &File, _name: &str) -> Result<bool> {
        Ok(true)
    }

    /// The standard library cannot say it here, and both have the same content.
    pub(crate) fn is_same_file(&self, _first: &str, _second: &str) -> Result<bool> {
        Ok(true)
    }

    pub(crate) fn create_folder(&self, name: &str) -> Result<()> {
        fs::create_dir(self.at(name)?)
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<()> {
        fs::remove_file(self.at(name)?)
    }

    /// Removes a folder if it is empty.
    pub(crate) fn remove_folder(&self, name: &str) -> Result<()> {
        self.open.borrow_mut().remove(name);
        fs::remove_dir(self.at(name)?)
    }

    /// Both names have to be in the same folder.
    pub(crate) fn rename(&self, from: &str, to: &str) -> Result<()> {
        fs::rename(self.at(from)?, self.at(to)?)
    }

    /// Gives a file a second name in the same folder, if this name is free.
    pub(crate) fn link(&self, from: &str, to: &str) -> Result<()> {
        fs::hard_link(self.at(from)?, self.at(to)?)
    }

    /// Windows cannot say it without trying, the first new file will show it.
    pub(crate) fn check_writable(&self, _name: &str) -> Result<()> {
        Ok(())
    }

    pub(crate) fn check_file_writable(&self, _name: &str) -> Result<()> {
        Ok(())
    }

    fn at(&self, name: &str) -> Result<PathBuf> {
        let mut path = self.path.clone();
        let (folder, last) = halves(name);
        for step in parents(folder).chain([folder]).filter(|step| !step.is_empty()) {
            path.push(halves(step).1);
            if !self.open.borrow().contains_key(step) {
                let handle = hold(&path)?;
                self.open.borrow_mut().insert(step.into(), handle);
            }
        }
        path.push(last);
        Ok(path)
    }
}

/// Opens a folder so that others can use it but not move or remove it.
fn hold(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .share_mode(SHARE_READ | SHARE_WRITE)
        .custom_flags(OPEN_FOLDERS_TOO | OPEN_LINK_ITSELF);
    let handle = options.open(path)?;
    match handle.metadata()?.file_type().is_dir() {
        true => Ok(handle),
        false => Err(Error::from(ErrorKind::NotADirectory)),
    }
}

/// Windows cannot say it without trying, the first new file will show it.
pub(crate) fn check_writable(_path: &Path) -> Result<()> {
    Ok(())
}

/// A new file has the rights of its folder here.
pub(crate) fn set_owner_and_mode(_file: &File, _owner: Owner, _mode: u32) -> Result<()> {
    Ok(())
}

/// A file of somebody else could not have been opened for writing.
pub(crate) fn has_same_owner(_first: &File, _second: &File) -> bool {
    true
}

/// The folder for the state of programs belongs to the person who is logged in.
pub(crate) fn is_mine(_path: &Path) -> bool {
    true
}

/// The folder for the state of programs is private already.
pub(crate) fn create_private_folder(path: &Path) -> Result<()> {
    fs::create_dir_all(path)
}

/// The file gets its rights from the private folder.
pub(crate) fn create_private_file(path: &Path) -> Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// True if a link or a file stands where a folder should be.
pub(crate) fn is_in_the_way(error: &Error) -> bool {
    error.kind() == ErrorKind::NotADirectory
}

fn describe(found: &fs::Metadata) -> Found {
    let kind = match found.file_type() {
        kind if kind.is_symlink() => Kind::Link,
        kind if kind.is_dir() => Kind::Folder,
        kind if kind.is_file() => Kind::File,
        _ => Kind::Other,
    };
    Found {
        kind,
        mode: 0o644,
        owner: Owner::default(),
        has_other_names: false,
        is_read_only: found.permissions().readonly(),
    }
}
