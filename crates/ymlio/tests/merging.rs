//! The command `merge` from outside: files, the list, and git with its settings. Nothing of this computer is used.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a test that cannot go on has to stop")]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BASE: &str = "services:\n  web:\n    image: nginx:1.27\n    restart: always\n";

/// A folder with a repository, a home folder of its own and a program `ymlio` in the path.
struct Place {
    folder: PathBuf,
    path: OsString,
}

impl Place {
    fn new(name: &str) -> Place {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("merging").join(name);
        // the rest of an earlier run
        let _ = fs::remove_dir_all(&folder);
        for part in ["bin", "home", "work"] {
            fs::create_dir_all(folder.join(part)).unwrap();
        }
        let program = Path::new(env!("CARGO_BIN_EXE_ymlio"))
            .with_file_name("examples")
            .join("merge");
        assert!(
            program.exists(),
            "the example merge is only there after 'cargo test' without --test"
        );
        std::os::unix::fs::symlink(program, folder.join("bin/ymlio")).unwrap();
        let mut path = folder.join("bin").into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        let place = Place { folder, path };
        place.git("init -q -b main");
        place
    }

    fn run(&self, program: &str, arguments: &[&str]) -> Output {
        let mut command = Command::new(program);
        let home = self.folder.join("home");
        command
            .args(arguments)
            .current_dir(self.folder.join("work"))
            .env_clear();
        command
            .env("PATH", &self.path)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for role in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{role}_NAME"), "test");
            command.env(format!("GIT_{role}_EMAIL"), "test@example.org");
        }
        command.output().unwrap()
    }

    /// Returns the exit code and everything that was printed.
    fn ymlio(&self, arguments: &str) -> (i32, String) {
        let arguments: Vec<&str> = arguments.split(' ').collect();
        let output = self.run("ymlio", &arguments);
        let text = [output.stdout, output.stderr].map(|part| String::from_utf8(part).unwrap());
        (output.status.code().unwrap(), text.concat())
    }

    fn git(&self, arguments: &str) -> (i32, String) {
        let arguments: Vec<&str> = arguments.split(' ').collect();
        let output = self.run("git", &arguments);
        let text = [output.stdout, output.stderr].map(|part| String::from_utf8(part).unwrap());
        (output.status.code().unwrap(), text.concat())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.join("work").join(name)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.file(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }

    /// A branch from main where the file has this content.
    fn branch(&self, name: &str, text: &str) {
        self.git(&format!("checkout -q -b {name} main"));
        self.write("compose.yml", text);
        self.git(&format!("commit -q -a -m {name}"));
    }

    /// A repository with ymlio as its merge, and three branches that changed the file.
    fn with_branches(name: &str) -> Place {
        let place = Place::new(name);
        place.write("compose.yml", BASE);
        place.git("add -A");
        place.git("commit -q -m base");
        place.branch("image", &BASE.replace("1.27", "1.29"));
        place.branch("restart", &BASE.replace("always", "unless-stopped"));
        place.branch("other", &BASE.replace("1.27", "1.30"));
        assert_eq!(place.ymlio("merge --install").0, 0);
        place.git("checkout -q image");
        place
    }
}

#[test]
fn a_new_version_comes_into_the_own_file() {
    let place = Place::new("new-version");
    place.write("old.yaml", "tag: 1\nreplicas: 1\nmemory: 128Mi\n");
    place.write("my.yaml", "tag: 2 # tested\nreplicas: 1\nmemory: 128Mi\n");
    place.write("new.yaml", "tag: 1\nreplicas: 1\nmemory: 256Mi\nport: 80\n");
    let (code, shown) = place.ymlio("merge old.yaml my.yaml new.yaml -o my.yaml --dry-run");
    let list = "new from new.yaml\n  memory: 128Mi -> 256Mi\n  port: 80\nkept from my.yaml\n  tag: 1 -> 2\n";
    assert_eq!((code, shown.as_str()), (0, list));
    assert_eq!(place.read("my.yaml"), "tag: 2 # tested\nreplicas: 1\nmemory: 128Mi\n");
    assert_eq!(
        place.ymlio("merge old.yaml my.yaml new.yaml -o my.yaml"),
        (0, list.to_string())
    );
    assert_eq!(
        place.read("my.yaml"),
        "tag: 2 # tested\nreplicas: 1\nmemory: 256Mi\nport: 80\n"
    );
}

#[test]
fn the_result_goes_to_the_output_and_the_list_to_the_messages() {
    let place = Place::new("output");
    for (name, text) in [
        ("b.yml", "a: 1\nb: 1\n"),
        ("o.yml", "a: 2\nb: 1\n"),
        ("t.yml", "a: 3\nb: 2\n"),
    ] {
        place.write(name, text);
    }
    let output = place.run("ymlio", &["merge", "b.yml", "o.yml", "t.yml"]);
    assert_eq!(output.status.code(), Some(1));
    let result = "<<<<<<< o.yml\na: 2\n=======\na: 3\n>>>>>>> t.yml\nb: 2\n";
    assert_eq!(String::from_utf8(output.stdout).unwrap(), result);
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "new from t.yml\n  b: 1 -> 2\nchanged in both, you decide\n  a: 2 in o.yml, 3 in t.yml\n1 conflict is left, look \
         for <<<<<<< in the result\n"
    );
    place.write("other.yml", "mine: 1\n");
    let (code, shown) = place.ymlio("merge b.yml o.yml t.yml -o other.yml");
    assert_eq!(code, 2, "{shown}");
    assert_eq!(
        place.read("other.yml"),
        "mine: 1\n",
        "a file that is none of the three stays"
    );
    assert_eq!(place.ymlio("merge b.yml o.yml t.yml -o other.yml --force").0, 1);
    assert_eq!(place.read("other.yml"), result);
}

#[test]
fn the_list_says_where_each_change_comes_from() {
    let place = Place::new("list");
    place.write("b.yml", "a: 1\nb: 1\n");
    place.write("o.yml", "a: 2\nb: 1\n");
    place.write("t.yml", "a: 2\nb: 1 # new\n");
    place.write("i.yml", "{{- if .x }}\na: 1\n{{- end }}\n");
    for (files, expected) in [
        ("b.yml b.yml b.yml", "the three files are the same\n"),
        ("b.yml o.yml o.yml", "the same change in both\n  a: 1 -> 2\n"),
        ("b.yml o.yml b.yml", "kept from o.yml\n  a: 1 -> 2\n"),
        ("b.yml b.yml o.yml", "new from o.yml\n  a: 1 -> 2\n"),
        ("o.yml o.yml t.yml", "only comments or the layout were changed\n"),
        ("b.yml b.yml i.yml", "the changes of both files are in the result\n"),
    ] {
        assert_eq!(
            place.ymlio(&format!("merge {files} --dry-run")),
            (0, expected.to_string()),
            "{files}"
        );
    }
}

/// The history goes over cross, so git merges the two bases first, and their conflict is in the base.
#[test]
fn git_uses_it_for_a_criss_cross_history() {
    let place = Place::with_branches("criss-cross");
    place.git("merge -q other");
    place.write("compose.yml", &BASE.replace("1.27", "1.29"));
    place.git("commit -q -a -m ours");
    place.git("checkout -q other");
    place.git("merge -q image~1");
    place.write("compose.yml", &BASE.replace("1.27", "1.30"));
    place.git("commit -q -a -m theirs");
    let (code, shown) = place.git("merge image");
    let text = place.read("compose.yml");
    assert!(
        code == 1 && text.contains("1.29") && text.contains("1.30") && text.contains("<<<<<<<"),
        "{shown}{text}"
    );
}

#[test]
fn git_uses_it_for_single_commits_too() {
    let place = Place::with_branches("single-commits");
    for command in ["cherry-pick restart", "rebase -q restart"] {
        place.git("checkout -q -B try image");
        assert_eq!(place.git(command).0, 0, "{command}");
        let expected = BASE.replace("1.27", "1.29").replace("always", "unless-stopped");
        assert_eq!(place.read("compose.yml"), expected, "{command}");
    }
}

#[test]
fn without_a_base_nothing_is_guessed() {
    let place = Place::new("no-base");
    place.write("o.yml", "a: 1\n");
    let (code, shown) = place.ymlio("merge b.yml o.yml o.yml -o o.yml");
    assert!(
        code == 2 && shown.contains("there is no file b.yml") && shown.contains("helm show values"),
        "{shown}"
    );
    let (code, shown) = place.ymlio("merge o.yml o.yml");
    assert!(code == 2 && shown.contains("three files"), "{shown}");
}

#[test]
fn git_takes_both_changes_of_neighbours() {
    let place = Place::with_branches("neighbours");
    assert_eq!(place.git("merge -q restart -m both").0, 0);
    let expected = BASE.replace("1.27", "1.29").replace("always", "unless-stopped");
    assert_eq!(place.read("compose.yml"), expected);
    assert_eq!(place.git("status --porcelain").1, "", "no file is left over");
}

#[test]
fn git_stops_at_a_conflict_and_the_message_names_the_path() {
    let place = Place::with_branches("conflict");
    let (code, shown) = place.git("merge other");
    assert_eq!(code, 1);
    assert!(
        shown.contains("ymlio: compose.yml: a conflict at services.web.image"),
        "{shown}"
    );
    let expected = "<<<<<<< ours\n    image: nginx:1.29\n=======\n    image: nginx:1.30\n>>>>>>> theirs\n";
    assert_eq!(
        place.read("compose.yml"),
        BASE.replace("    image: nginx:1.27\n", expected)
    );
}

/// Without this, the file would hold only our version and look as if it were merged.
#[test]
fn git_merges_the_file_itself_if_ymlio_fails() {
    let place = Place::with_branches("fails");
    for script in [None, Some("exit 101"), Some("kill -9 $$")] {
        let program = place.folder.join("bin/ymlio");
        fs::remove_file(&program).unwrap();
        if let Some(script) = script {
            fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(place.git("merge -q other").0, 1, "{script:?}");
        let text = place.read("compose.yml");
        assert!(
            text.contains("<<<<<<< ours") && text.contains("1.29") && text.contains("1.30"),
            "{text}"
        );
        place.git("merge --abort");
        if script.is_none() {
            fs::write(&program, "").unwrap();
        }
    }
}

#[test]
fn the_settings_of_git_come_and_go_without_a_trace() {
    let place = Place::new("settings");
    place.write(".gitattributes", "lock.yaml -merge\n\"my file.yml\" merge=union\n");
    place.write(".git/info/attributes", "*.txt text\n");
    for name in ["lock.yaml", "my file.yml", "a.yml"] {
        place.write(name, "a: 1\n");
    }
    place.git("add -A");
    let files = [".git/config", ".git/info/attributes"];
    let before = files.map(|file| place.read(file));
    let (code, shown) = place.ymlio("merge --install --dry-run");
    assert!(code == 0 && shown.contains("+ *.yml merge=ymlio"), "{shown}");
    assert_eq!(files.map(|file| place.read(file)), before);

    let (code, shown) = place.ymlio("merge --install");
    assert_eq!(code, 0, "{shown}");
    for (file, before) in files.iter().zip(&before) {
        let after = place.read(file);
        let new = after.strip_prefix(before.as_str()).unwrap();
        assert!(!new.is_empty() && shown.contains(file), "{shown}");
        for line in new.lines().filter(|line| !line.contains("driver")) {
            assert!(shown.contains(&format!("  + {line}\n")), "{line} is not in\n{shown}");
        }
    }
    let settings = place.run("git", &["check-attr", "merge", "a.yml", "lock.yaml", "my file.yml"]);
    assert_eq!(
        String::from_utf8(settings.stdout).unwrap(),
        "a.yml: merge: ymlio\nlock.yaml: merge: unset\nmy file.yml: merge: union\n",
        "files with a setting of their own keep it"
    );
    assert!(place.ymlio("merge --install").1.contains("nothing was changed"));

    let (code, shown) = place.ymlio("merge --uninstall");
    assert!(code == 0 && shown.contains("- *.yml merge=ymlio"), "{shown}");
    assert_eq!(files.map(|file| place.read(file)), before);
    assert!(place.ymlio("merge --uninstall").1.contains("nothing was changed"));
}

#[test]
fn the_settings_can_be_for_all_repositories() {
    let place = Place::new("everywhere");
    place.write("a.yml", "a: 1\n");
    let home = place.folder.join("home");
    fs::write(home.join(".gitconfig"), "[core]\n\tattributesFile = ~/my-attributes\n").unwrap();
    assert_eq!(place.ymlio("merge --install --global").0, 0);
    let attributes = fs::read_to_string(home.join("my-attributes")).unwrap();
    assert!(attributes.contains("*.yaml merge=ymlio\n"), "{attributes}");
    assert_eq!(place.git("check-attr merge a.yml").1, "a.yml: merge: ymlio\n");
    assert_eq!(place.ymlio("merge --uninstall --global").0, 0);
    assert!(
        !home.join("my-attributes").exists(),
        "a file that was made for it goes again"
    );
    assert_eq!(
        fs::read_to_string(home.join(".gitconfig")).unwrap(),
        "[core]\n\tattributesFile = ~/my-attributes\n"
    );
}

#[test]
fn outside_of_a_repository_the_settings_need_another_place() {
    let place = Place::new("outside");
    fs::remove_dir_all(place.file(".git")).unwrap();
    let output = Command::new(place.folder.join("bin/ymlio"))
        .args(["merge", "--install"])
        .current_dir(place.folder.join("work"))
        .env("GIT_CEILING_DIRECTORIES", &place.folder)
        .output()
        .unwrap();
    let shown = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.code() == Some(2) && shown.contains("--global"), "{shown}");
}
