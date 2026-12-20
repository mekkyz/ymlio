//! Shows that the notes of a stopped run come from this person on this computer, and not from a repository or an archive.

use std::env;
use std::fs;
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key(u64, u64);

impl Key {
    /// The key of this person, which is made at its first use. `None` if there is no place for it.
    pub(super) fn own() -> Option<Key> {
        #[cfg(test)]
        return tests::KEY.get();
        #[cfg(not(test))]
        Key::at(&folder()?.join("key"))
    }

    #[cfg_attr(test, allow(dead_code, reason = "the tests have keys of their own"))]
    fn at(file: &Path) -> Option<Key> {
        read(file).or_else(|| {
            // another run may be faster, then its key counts
            let _ = create(file);
            read(file)
        })
    }

    /// Nobody can work this out for another text without the key.
    pub(super) fn proof(self, text: &str) -> String {
        #[expect(deprecated, reason = "the only hash with a key in the standard library, SipHash 2-4")]
        let mut hasher = std::hash::SipHasher::new_with_keys(self.0, self.1);
        std::hash::Hasher::write(&mut hasher, text.as_bytes());
        format!("{:016x}", std::hash::Hasher::finish(&hasher))
    }
}

fn read(file: &Path) -> Option<Key> {
    let text = fs::read_to_string(file).ok()?;
    let (first, second) = text.trim_end().split_once('-')?;
    let number = |text: &str| u64::from_str_radix(text, 16).ok().filter(|_| text.len() == 16);
    Some(Key(number(first)?, number(second)?))
}

fn create(file: &Path) -> Result<()> {
    let folder = file.parent().ok_or(ErrorKind::NotFound)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let new = folder.join(format!("key-{}", super::name::random()));
    let result = write(&new).and_then(|()| match fs::hard_link(&new, file) {
        // what stands there is no key, or the disk knows no second names
        Err(_) if read(file).is_none() => fs::rename(&new, file),
        _ => Ok(()),
    });
    let _ = fs::remove_file(&new);
    result
}

fn write(file: &Path) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(file)?;
    writeln!(file, "{}-{}", super::name::random(), super::name::random())?;
    file.sync_all()
}

/// Where programs keep what they need from one run to the next.
#[cfg_attr(test, allow(dead_code, reason = "the tests have keys of their own"))]
fn folder() -> Option<PathBuf> {
    let absolute = |name: &str| env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let place = if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute("XDG_STATE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".local/state")))
    };
    place.map(|place| place.join("ymlio"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    thread_local! {
        pub(crate) static KEY: std::cell::Cell<Option<Key>> = const { std::cell::Cell::new(Some(Key(1, 2))) };
    }

    impl Key {
        pub(crate) fn of_a_test(number: u64) -> Key {
            Key(number, number)
        }
    }

    #[test]
    fn a_key_is_made_once_and_stays() {
        let folder = crate::files::tests::TestFolder::new();
        let file = folder.join("state/ymlio/key");
        let key = Key::at(&file).unwrap();
        assert!(Key::at(&file).unwrap() == key && Key::at(&folder.join("other")).unwrap() != key);
        assert_eq!(folder.names(), ["other", "state", "state/ymlio", "state/ymlio/key"]);
        fs::write(&file, "half").unwrap();
        assert!(Key::at(&file).is_some_and(|new| new != key));
        fs::write(folder.join("file"), "").unwrap();
        assert!(Key::at(&folder.join("file/key")).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_proof_belongs_to_one_key_and_one_text() {
        let proof = Key(1, 2).proof("a");
        assert_eq!((proof.len(), &proof), (16, &Key(1, 2).proof("a")));
        assert!(proof != Key(1, 2).proof("b") && proof != Key(1, 3).proof("a"));
    }
}
