//! Small repositories for the tests, made with the usual git and without any setting of this computer.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test that cannot go on has to stop")]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Output};

pub(crate) struct Repository {
    folder: PathBuf,
    /// Each commit is made one day later.
    day: Cell<u32>,
}

impl Repository {
    pub(crate) fn new(name: &str) -> Repository {
        Repository::with(name, &[])
    }

    /// A new repository with more arguments for `git init`.
    pub(crate) fn with(name: &str, arguments: &[&str]) -> Repository {
        // git on Windows needs the letter of the drive, also if the tests were built on another system
        let place = std::path::absolute(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let folder = place.join("history").join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let repository = Repository {
            folder,
            day: Cell::new(2),
        };
        let mut all = vec!["init", "-q", "-b", "main"];
        all.extend(arguments);
        repository.git(&all);
        repository
    }

    pub(crate) fn path(&self, file: &str) -> String {
        self.folder.join(file).to_str().unwrap().to_string()
    }

    /// A folder next to this repository that does not exist yet.
    pub(crate) fn beside(&self, name: &str) -> String {
        let folder = self.folder.with_file_name(name);
        let _ = std::fs::remove_dir_all(&folder);
        folder.to_str().unwrap().to_string()
    }

    /// The build folder can be inside of a repository, so this is in the folder for temporary files.
    fn outside_folder(&self) -> PathBuf {
        let name = self.folder.file_name().unwrap().to_str().unwrap();
        std::env::temp_dir().join(format!("ymlio-history-{}-{name}", std::process::id()))
    }

    /// A file outside of every repository.
    pub(crate) fn outside(&self, name: &str, text: &str) -> String {
        let file = self.outside_folder().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        file.to_str().unwrap().to_string()
    }

    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command.current_dir(&self.folder);
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // no work of git in the background while files are compared
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "maintenance.auto")
            .env("GIT_CONFIG_VALUE_0", "false")
            .env("GIT_CONFIG_KEY_1", "gc.auto")
            .env("GIT_CONFIG_VALUE_1", "0");
        command
    }

    pub(crate) fn try_git(&self, arguments: &[&str]) -> Output {
        self.command().args(arguments).output().unwrap()
    }

    #[track_caller]
    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        check(arguments, self.try_git(arguments))
    }

    /// The last commit as the notes name it.
    pub(crate) fn newest(&self) -> String {
        self.git(&["rev-parse", "--short=8", "HEAD"]).trim().to_string()
    }

    pub(crate) fn set_day(&self, day: u32) {
        self.day.set(day);
    }

    fn commit_all(&self, author: &str, subject: &str) {
        self.git(&["add", "-A"]);
        let day = self.day.get();
        self.day.set(day + 1);
        // every month has 28 days here, and without a time zone it is the same day everywhere
        let date = format!("2026-{:02}-{:02}T10:00:00", (day - 1) / 28 + 1, (day - 1) % 28 + 1);
        let mail = format!("{}@example.org", author.to_lowercase().replace(' ', "."));
        let arguments = ["commit", "-q", "--allow-empty", "--no-verify", "-m", subject];
        let mut command = self.command();
        for role in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{role}_NAME"), author);
            command.env(format!("GIT_{role}_EMAIL"), &mail);
            command.env(format!("GIT_{role}_DATE"), &date);
        }
        check(&arguments, command.args(arguments).output().unwrap());
    }

    pub(crate) fn write(&self, file: &str, text: &str) {
        self.write_bytes(file, text.as_bytes());
    }

    fn write_bytes(&self, file: &str, bytes: &[u8]) {
        let path = self.folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    pub(crate) fn delete(&self, file: &str) {
        let _ = std::fs::remove_file(self.folder.join(file));
    }

    pub(crate) fn commit(&self, author: &str, subject: &str, files: &[(&str, &str)]) {
        for (file, text) in files {
            self.write(file, text);
        }
        self.commit_all(author, subject);
    }

    /// A commit that git would not make, with these lines for the author and the committer.
    #[cfg(unix)]
    pub(crate) fn commit_raw(&self, author: &str, committer: &str, subject: &str, files: &[(&str, &str)]) {
        for (file, text) in files {
            self.write(file, text);
        }
        self.git(&["add", "-A"]);
        let [tree, parent] = [&["write-tree"][..], &["rev-parse", "HEAD"]].map(|arguments| self.git(arguments));
        let (tree, parent) = (tree.trim(), parent.trim());
        let text = format!("tree {tree}\nparent {parent}\nauthor {author}\ncommitter {committer}\n\n{subject}\n");
        let file = self.outside("commit", &text);
        let commit = self.git(&["hash-object", "-t", "commit", "-w", "--literally", &file]);
        self.git(&["update-ref", "refs/heads/main", commit.trim()]);
    }

    pub(crate) fn commit_bytes(&self, author: &str, subject: &str, file: &str, bytes: &[u8]) {
        self.write_bytes(file, bytes);
        self.commit_all(author, subject);
    }

    /// Merges a branch. The files are the result, whatever git thinks of it.
    pub(crate) fn merge(&self, author: &str, subject: &str, branch: &str, files: &[(&str, &str)]) {
        self.try_git(&[
            "-c",
            "user.name=x",
            "-c",
            "user.email=x",
            "merge",
            "-q",
            "--no-ff",
            "--no-commit",
            branch,
        ]);
        self.commit(author, subject, files);
        let parents = self.git(&["show", "-s", "--format=%P"]);
        assert_eq!(parents.split_whitespace().count(), 2, "this is no merge");
    }

    pub(crate) fn clone(&self, name: &str, arguments: &[&str]) -> Repository {
        let folder = PathBuf::from(self.beside(name));
        let from = self.folder.to_str().unwrap().replace(std::path::MAIN_SEPARATOR, "/");
        let from = format!("file:///{}", from.trim_start_matches('/'));
        let mut all = vec!["clone", "-q"];
        all.extend(arguments);
        all.extend([from.as_str(), folder.to_str().unwrap()]);
        self.git(&all);
        Repository {
            folder,
            day: Cell::new(self.day.get()),
        }
    }

    /// All files of the folder with their size and the time of their last change.
    pub(crate) fn list_files(&self) -> BTreeMap<PathBuf, (u64, std::time::SystemTime)> {
        let mut found = BTreeMap::new();
        let mut open = vec![self.folder.clone()];
        while let Some(folder) = open.pop() {
            for item in std::fs::read_dir(folder).unwrap() {
                let item = item.unwrap();
                let about = item.metadata().unwrap();
                if about.is_dir() {
                    // Windows writes the time of a folder later
                    found.insert(item.path(), (0, std::time::SystemTime::UNIX_EPOCH));
                    open.push(item.path());
                } else {
                    found.insert(item.path(), (about.len(), about.modified().unwrap()));
                }
            }
        }
        found
    }

    /// Writes a program that leaves a mark when it runs.
    #[cfg(unix)]
    pub(crate) fn trap(&self, file: &str, marker: &str) -> String {
        let path = self.path(file);
        write_program(&path, &format!("echo \"$0 $*\" >> '{marker}'\nexit 1\n"));
        path
    }

    /// Makes sure that each object is a file of its own.
    #[cfg(unix)]
    pub(crate) fn loose_objects(&self) {
        let packs = self.folder.join(".git/objects/pack");
        assert_eq!(std::fs::read_dir(packs).map_or(0, Iterator::count), 0);
    }

    #[cfg(unix)]
    pub(crate) fn remove_object(&self, id: &str) {
        let (folder, name) = id.split_at(2);
        std::fs::remove_file(self.folder.join(".git/objects").join(folder).join(name)).unwrap();
    }

    /// `ymlio log` in a folder of the repository: its exit code, its output and its messages.
    pub(crate) fn log(&self, folder: &str, arguments: &[&str]) -> (Option<i32>, String, String) {
        let mut command = log_program();
        let output = command
            .args(arguments)
            .current_dir(self.folder.join(folder))
            .output()
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (output.status.code(), text(output.stdout), text(output.stderr))
    }

    /// The ids are other ones in each run of a changed test.
    pub(crate) fn hide_ids(&self, text: &str) -> String {
        let ids = self.git(&["log", "--all", "--format=%h", "--abbrev=8"]);
        ids.lines().fold(text.to_string(), |text, id| text.replace(id, "ID"))
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.outside_folder());
    }
}

#[track_caller]
fn check(arguments: &[&str], output: Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {arguments:?}: {error}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `ymlio log`, without a pipe that could be a person.
pub(crate) fn log_program() -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_ymlio"));
    command.arg("log").env_remove("CI").env_remove("NO_COLOR");
    command
}

/// JSON as it was read, only as much as the tests need.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Json {
    Null,
    Number(i64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    #[track_caller]
    pub(crate) fn get(&self, key: &str) -> &Json {
        let Json::Map(entries) = self else {
            panic!("{self:?} is no map");
        };
        let found = entries.iter().find(|(name, _)| name == key);
        &found.unwrap_or_else(|| panic!("{key} is missing in {self:?}")).1
    }

    #[track_caller]
    pub(crate) fn list(&self) -> &[Json] {
        let Json::List(items) = self else {
            panic!("{self:?} is no list");
        };
        items
    }

    #[track_caller]
    pub(crate) fn text(&self) -> &str {
        let Json::Text(text) = self else {
            panic!("{self:?} is no text");
        };
        text
    }
}

pub(crate) fn read_json(text: &str) -> Json {
    let mut characters = text.chars().peekable();
    let json = read_value(&mut characters);
    assert_eq!(
        characters.collect::<String>().trim(),
        "",
        "there is something after the JSON"
    );
    json
}

type Characters<'text> = std::iter::Peekable<std::str::Chars<'text>>;

fn skip_blanks(characters: &mut Characters) {
    while characters
        .next_if(|character| character.is_ascii_whitespace())
        .is_some()
    {}
}

fn read_value(characters: &mut Characters) -> Json {
    skip_blanks(characters);
    match characters.next().unwrap() {
        '"' => Json::Text(read_text(characters)),
        '[' => Json::List(read_items(characters, ']', read_value)),
        '{' => Json::Map(read_items(characters, '}', |characters| {
            skip_blanks(characters);
            assert_eq!(characters.next(), Some('"'));
            let key = read_text(characters);
            assert_eq!(characters.next(), Some(':'));
            (key, read_value(characters))
        })),
        'n' => {
            assert_eq!(characters.take(3).collect::<String>(), "ull");
            Json::Null
        }
        first => {
            let mut number = String::from(first);
            while let Some(digit) = characters.next_if(char::is_ascii_digit) {
                number.push(digit);
            }
            Json::Number(number.parse().unwrap())
        }
    }
}

fn read_items<Item>(characters: &mut Characters, end: char, read: fn(&mut Characters) -> Item) -> Vec<Item> {
    let mut items = Vec::new();
    skip_blanks(characters);
    if characters.next_if_eq(&end).is_some() {
        return items;
    }
    loop {
        items.push(read(characters));
        skip_blanks(characters);
        match characters.next() {
            Some(',') => {}
            mark => {
                assert_eq!(mark, Some(end));
                return items;
            }
        }
    }
}

fn read_text(characters: &mut Characters) -> String {
    let mut text = String::new();
    loop {
        match characters.next().unwrap() {
            '"' => return text,
            '\\' => text.push(match characters.next().unwrap() {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'u' => {
                    let digits: String = characters.by_ref().take(4).collect();
                    char::from_u32(u32::from_str_radix(&digits, 16).unwrap()).unwrap()
                }
                character => character,
            }),
            character => {
                assert!(!character.is_control(), "a control character in {text:?}");
                text.push(character);
            }
        }
    }
}

/// Another process writes it. A test that starts git at this moment would keep it open, and then it cannot run.
#[cfg(unix)]
pub(crate) fn write_program(file: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    let text = format!("{file}.text");
    std::fs::write(&text, format!("#!/bin/sh\n{script}")).unwrap();
    assert!(Command::new("cp").args([&text, file]).status().unwrap().success());
    std::fs::remove_file(text).unwrap();
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
}
