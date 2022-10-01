//! An open folder. Everything happens relative to it, and no link is followed on the way to a name.

use super::{Found, Kind, Owner};
use crate::files::name::{halves, parents};
use rustix::fs::{
    Access, AtFlags, CWD, FileType, Gid, Mode, OFlags, Stat, Uid, accessat, fchmod, fchown, fstat, linkat, mkdirat,
    openat, renameat, stat, statat, unlinkat,
};
use rustix::io::Errno;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::rc::Rc;

// a folder without the right to read it can still be used on Linux
#[cfg(any(target_os = "linux", target_os = "android"))]
const FOLDER: OFlags = OFlags::PATH.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC);
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const FOLDER: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC);
// a pipe must not stop the program
const EXISTING: OFlags = OFlags::NOFOLLOW.union(OFlags::NONBLOCK).union(OFlags::CLOEXEC);
const NEW: OFlags = OFlags::CREATE
    .union(OFlags::EXCL)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
/// So many folders stay open, macOS allows 256 open files in all.
const MOST_OPEN: usize = 100;

pub(crate) struct Folder {
    handle: Rc<OwnedFd>,
    open: RefCell<BTreeMap<String, Rc<OwnedFd>>>,
}

impl Folder {
    /// Opens the folder that the person named, links are followed here.
    pub(crate) fn open(path: &Path) -> Result<Folder> {
        let handle = Rc::new(openat(CWD, path, FOLDER, Mode::empty())?);
        Ok(Folder {
            handle,
            open: RefCell::default(),
        })
    }

    /// True if the path still leads to this folder.
    pub(crate) fn is_at(&self, path: &Path) -> bool {
        matches!((fstat(&self.handle), stat(path)), (Ok(here), Ok(there)) if is_same(&here, &there))
    }

    /// True if the name still leads to the same folder as at its first use.
    pub(crate) fn is_still_there(&self, name: &str) -> bool {
        let Some(known) = self.open.borrow().get(name).cloned() else {
            return true;
        };
        let Ok(now) = self.walk(name) else { return false };
        matches!((fstat(&known), fstat(&now)), (Ok(before), Ok(now)) if is_same(&before, &now))
    }

    /// Only needed where an open folder cannot be removed.
    pub(crate) fn close(&mut self) {}

    /// What has this name, `None` if it or its folder is missing.
    pub(crate) fn look(&self, name: &str) -> Result<Option<Found>> {
        let found = self
            .at(name)
            .and_then(|(folder, last)| Ok(statat(&*folder, last, AtFlags::SYMLINK_NOFOLLOW)?));
        match found {
            Ok(found) => Ok(Some(describe(&found))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>> {
        let (folder, last) = self.at(name)?;
        let mut file = File::from(openat(&*folder, last, OFlags::RDONLY | EXISTING, Mode::empty())?);
        if !file.metadata()?.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "this is no normal file"));
        }
        let mut content = Vec::new();
        file.read_to_end(&mut content)?;
        Ok(content)
    }

    /// Creates a file that nobody has, the umask takes its share of the mode.
    pub(crate) fn create(&self, name: &str, mode: u32) -> Result<File> {
        let (folder, last) = self.at(name)?;
        Ok(openat(&*folder, last, OFlags::RDWR | NEW, raw_mode(mode))?.into())
    }

    /// Opens an existing file to change it, or only to read it if nothing else is allowed.
    pub(crate) fn open_existing(&self, name: &str) -> Result<File> {
        let (folder, last) = self.at(name)?;
        let open = |flags| openat(&*folder, last, flags | EXISTING, Mode::empty());
        let opened = open(OFlags::RDWR).or_else(|error| match Error::from(error).kind() {
            ErrorKind::PermissionDenied => open(OFlags::RDONLY),
            _ => Err(error),
        });
        Ok(opened?.into())
    }

    /// True if the name still belongs to this open file.
    pub(crate) fn is_file_at(&self, file: &File, name: &str) -> Result<bool> {
        let here = fstat(file)?;
        let (folder, last) = self.at(name)?;
        match statat(&*folder, last, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(there) => Ok(is_same(&here, &there)),
            Err(error) if Error::from(error).kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn is_same_file(&self, first: &str, second: &str) -> Result<bool> {
        let ((first_folder, first), (second_folder, second)) = (self.at(first)?, self.at(second)?);
        let first = statat(&*first_folder, first, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok(is_same(
            &first,
            &statat(&*second_folder, second, AtFlags::SYMLINK_NOFOLLOW)?,
        ))
    }

    pub(crate) fn create_folder(&self, name: &str) -> Result<()> {
        let (folder, last) = self.at(name)?;
        Ok(mkdirat(&*folder, last, raw_mode(0o755))?)
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<()> {
        let (folder, last) = self.at(name)?;
        Ok(unlinkat(&*folder, last, AtFlags::empty())?)
    }

    /// Removes a folder if it is empty.
    pub(crate) fn remove_folder(&self, name: &str) -> Result<()> {
        let (folder, last) = self.at(name)?;
        unlinkat(&*folder, last, AtFlags::REMOVEDIR)?;
        self.open.borrow_mut().remove(name);
        Ok(())
    }

    /// Both names have to be in the same folder.
    pub(crate) fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (folder, last) = self.at(from)?;
        Ok(renameat(&*folder, last, &*folder, halves(to).1)?)
    }

    /// Gives a file a second name in the same folder, if this name is free.
    pub(crate) fn link(&self, from: &str, to: &str) -> Result<()> {
        #[cfg(test)]
        if tests::WITHOUT_LINKS.get() {
            return Err(ErrorKind::Unsupported.into());
        }
        let (folder, last) = self.at(from)?;
        Ok(linkat(&*folder, last, &*folder, halves(to).1, AtFlags::empty())?)
    }

    /// Fails if nothing can be created in this folder, the empty name is the top.
    pub(crate) fn check_writable(&self, name: &str) -> Result<()> {
        let folder = self.folder(name)?;
        Ok(accessat(
            &*folder,
            ".",
            Access::WRITE_OK | Access::EXEC_OK,
            AtFlags::empty(),
        )?)
    }

    pub(crate) fn check_file_writable(&self, name: &str) -> Result<()> {
        let (folder, last) = self.at(name)?;
        Ok(accessat(&*folder, last, Access::WRITE_OK, AtFlags::empty())?)
    }

    fn at<'name>(&self, name: &'name str) -> Result<(Rc<OwnedFd>, &'name str)> {
        let (folder, last) = halves(name);
        Ok((self.folder(folder)?, last))
    }

    fn folder(&self, name: &str) -> Result<Rc<OwnedFd>> {
        if name.is_empty() {
            return Ok(self.handle.clone());
        }
        if let Some(known) = self.open.borrow().get(name) {
            return Ok(known.clone());
        }
        let opened = self.walk(name)?;
        if self.open.borrow().len() < MOST_OPEN {
            self.open.borrow_mut().insert(name.into(), opened.clone());
        }
        Ok(opened)
    }

    fn walk(&self, name: &str) -> Result<Rc<OwnedFd>> {
        let mut folder = self.handle.clone();
        for step in parents(name).chain([name]) {
            folder = Rc::new(openat(
                &*folder,
                halves(step).1,
                FOLDER | OFlags::NOFOLLOW,
                Mode::empty(),
            )?);
        }
        Ok(folder)
    }
}

/// Fails if nothing can be created in this folder.
pub(crate) fn check_writable(path: &Path) -> Result<()> {
    Ok(accessat(
        CWD,
        path,
        Access::WRITE_OK | Access::EXEC_OK,
        AtFlags::empty(),
    )?)
}

/// Gives a private file the owner and the mode of the old one. A group that is not the old one gets no new rights.
pub(crate) fn set_owner_and_mode(file: &File, owner: Owner, mode: u32) -> Result<()> {
    let (user, group) = (Uid::from_raw(owner.user), Gid::from_raw(owner.group));
    let is_kept = fchown(file, Some(user), Some(group)).is_ok() || fchown(file, None, Some(group)).is_ok();
    Ok(fchmod(
        file,
        raw_mode(if is_kept { mode } else { without_group(mode) }),
    )?)
}

fn without_group(mode: u32) -> u32 {
    mode & 0o707 | (mode & 0o007) << 3
}

/// True if both files belong to the same person.
pub(crate) fn has_same_owner(first: &File, second: &File) -> bool {
    matches!((fstat(first), fstat(second)), (Ok(first), Ok(second)) if first.st_uid == second.st_uid)
}

/// True if the person who runs the program owns this place.
pub(crate) fn is_mine(path: &Path) -> bool {
    stat(path).is_ok_and(|found| found.st_uid == rustix::process::geteuid().as_raw())
}

/// Creates a folder that only its owner can enter, with all folders above it. An old one becomes private too.
pub(crate) fn create_private_folder(path: &Path) -> Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    let found = fs::metadata(path)?;
    if !is_mine(path) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    if found.mode() & 0o077 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Creates a file that only its owner can read.
pub(crate) fn create_private_file(path: &Path) -> Result<File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// True if a link or a file stands where a folder should be.
pub(crate) fn is_in_the_way(error: &Error) -> bool {
    error.kind() == ErrorKind::NotADirectory || error.raw_os_error() == Some(Errno::LOOP.raw_os_error())
}

fn is_same(first: &Stat, second: &Stat) -> bool {
    (first.st_dev, first.st_ino) == (second.st_dev, second.st_ino)
}

fn describe(found: &Stat) -> Found {
    let kind = match FileType::from_raw_mode(found.st_mode) {
        FileType::RegularFile => Kind::File,
        FileType::Directory => Kind::Folder,
        FileType::Symlink => Kind::Link,
        _ => Kind::Other,
    };
    let mode = number(found.st_mode) & 0o777;
    let owner = Owner {
        user: found.st_uid,
        group: found.st_gid,
    };
    Found {
        kind,
        mode,
        owner,
        has_other_names: found.st_nlink > 1,
        is_read_only: mode & 0o222 == 0,
    }
}

/// The numbers of the system are shorter on macOS.
fn number(number: impl Into<u32>) -> u32 {
    number.into()
}

fn raw_mode(mode: u32) -> Mode {
    Mode::from_bits_truncate(mode as _)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// Not every disk knows hard links.
        pub(crate) static WITHOUT_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    fn no_link_is_followed_on_the_way_to_a_name() {
        let parent = crate::files::tests::TestFolder::new();
        parent.add("outside/a.yml", "outside");
        parent.add("target/b.yml", "inside");
        std::os::unix::fs::symlink("../outside", parent.join("target/link")).unwrap();
        std::os::unix::fs::symlink("b.yml", parent.join("target/file.yml")).unwrap();
        let before = parent.snapshot();
        let folder = Folder::open(&parent.join("target")).unwrap();
        assert_eq!(folder.look("link").unwrap().unwrap().kind, Kind::Link);
        assert_eq!(folder.read("b.yml").unwrap(), b"inside");
        let results = [
            folder.look("link/a.yml").map(|_| ()),
            folder.read("link/a.yml").map(|_| ()),
            folder.read("file.yml").map(|_| ()),
            folder.open_existing("file.yml").map(|_| ()),
            folder.create("link/new.yml", 0o644).map(|_| ()),
            folder.create_folder("link/new"),
            folder.remove_file("link/a.yml"),
            folder.rename("link/a.yml", "link/b.yml"),
            folder.link("link/a.yml", "link/b.yml"),
            folder.check_writable("link"),
        ];
        for (number, result) in results.into_iter().enumerate() {
            assert!(is_in_the_way(&result.unwrap_err()), "number {number}");
        }
        assert_eq!(parent.snapshot(), before);
    }

    #[test]
    fn a_foreign_group_gets_no_new_rights() {
        for (mode, expected) in [
            (0o640, 0o600),
            (0o644, 0o644),
            (0o664, 0o644),
            (0o755, 0o755),
            (0o770, 0o700),
        ] {
            assert_eq!(without_group(mode), expected, "{mode:o}");
        }
    }
}
