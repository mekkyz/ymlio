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
        for part in ["bin", "home", "temp", "work"] {
            fs::create_dir_all(folder.join(part)).unwrap();
        }
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ymlio"), folder.join("bin/ymlio")).unwrap();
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
            .env("TMPDIR", self.folder.join("temp"))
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
    assert!(code == 2 && shown.contains("THEIRS is missing"), "{shown}");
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
        let without = after
            .strip_prefix(before.as_str())
            .or_else(|| after.strip_suffix(before.as_str()));
        let new = without.unwrap();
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

/// A repository where the file has other bytes in the base, on the branch ours and on the branch theirs. A second file is
/// only changed by theirs.
fn with_versions(name: &str, file: &str, versions: [&[u8]; 3]) -> Place {
    let place = Place::new(name);
    let [base, ours, theirs] = versions;
    fs::write(place.file(file), base).unwrap();
    place.write("other", "1\n");
    place.git("add -A");
    place.git("commit -q -m base");
    for (branch, content) in [("theirs", theirs), ("ours", ours)] {
        place.git(&format!("checkout -q -b {branch} main"));
        fs::write(place.file(file), content).unwrap();
        if branch == "theirs" {
            place.write("other", "2\n");
        }
        place.git(&format!("commit -q -a -m {branch}"));
    }
    assert_eq!(place.ymlio("merge --install").0, 0);
    place
}

/// Puts another program in front of ymlio.
fn replace_program(place: &Place, script: &str) {
    let program = place.folder.join("bin/ymlio");
    fs::remove_file(&program).unwrap();
    fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

const KEPT: [&[u8]; 3] = [
    b"keep: 1\nold:\n  a: 1\n  b: 1\n",
    b"keep: 1\n",
    b"keep: 1\nold:\n  a: 1\n  x: 1\n  b: 1\n",
];

/// git would find no conflict between the result of ymlio and their version, so it must never merge them.
#[test]
fn a_conflict_stays_one_however_ymlio_ends() {
    let real = env!("CARGO_BIN_EXE_ymlio");
    for (number, script) in [
        "REAL \"$@\"; kill -9 $$",
        "REAL \"$@\"; exit 101",
        "exit 0",
        "exit 1",
        "exit 127",
        "printf 'a: [1' > \"$3\"; kill -9 $$",
        "exec REAL \"$@\" 2>/dev/full",
        "exec REAL \"$@\"",
    ]
    .into_iter()
    .enumerate()
    {
        // here the lines of git are a conflict too
        let versions: [&[u8]; 3] = [b"image: 1\n", b"image: 2\n", b"image: 3\n"];
        for (form, versions) in [("block", KEPT), ("line", versions)] {
            let place = with_versions(&format!("ends-{number}-{form}"), "c.yml", versions);
            replace_program(&place, &script.replace("REAL", real));
            let (code, shown) = place.git("merge -q theirs -m both");
            let text = place.read("c.yml");
            let is_open = !place.git("ls-files -u").1.is_empty();
            assert!(code == 1 && is_open, "{script}: {code} {shown}{text}");
            assert_eq!(text.matches("<<<<<<<").count(), 1, "{script}: {shown}{text}");
            assert!(
                !place.git("status --porcelain").1.contains("??"),
                "{script}: a file is left over"
            );
        }
    }
}

#[test]
fn binary_data_is_a_conflict_with_our_version_and_stops_nothing_else() {
    let cases: [(&str, [&[u8]; 3]); 4] = [
        ("secret", [b"\0X\0\x80\x01", b"\0X\0\x80\x02", b"\0X\0\x80\x03"]),
        ("lines", [b"a\0b\n1\n2\n3\n", b"a\0c\n1\n2\n3\n", b"a\0b\n1\n2\n4\n"]),
        (
            "utf-16",
            [b"a\0:\0 \x001\0\n\0", b"a\0:\0 \x002\0\n\0", b"a\0:\0 \x003\0\n\0"],
        ),
        ("one-line", [b"a\0b\n", b"a\0c\n", b"a\0d\n"]),
    ];
    for (name, versions) in cases {
        let place = with_versions(&format!("binary-{name}"), "x.yml", versions);
        let (code, shown) = place.git("merge theirs -m both");
        assert!(
            code == 1 && shown.contains("ymlio: x.yml: this is binary data"),
            "{shown}"
        );
        assert_eq!(fs::read(place.file("x.yml")).unwrap(), versions[1]);
        assert_eq!(place.read("other"), "2\n", "the other file is merged");
        assert_eq!(place.git("status --porcelain").1, "M  other\nUU x.yml\n");
    }
    let place = Place::new("binary-by-hand");
    for (file, content) in [("b.yml", b"a\0b\n"), ("o.yml", b"a\0c\n"), ("t.yml", b"a\0d\n")] {
        fs::write(place.file(file), content).unwrap();
    }
    let (code, shown) = place.ymlio("merge b.yml o.yml t.yml -o o.yml");
    assert!(code == 2 && shown.contains("binary data"), "{shown}");
    assert_eq!(fs::read(place.file("o.yml")).unwrap(), b"a\0c\n");
}

#[test]
fn what_git_has_to_merge_is_said_with_the_name_of_the_file() {
    let versions: [&[u8]; 3] = [
        b"n: \xFC\na: 1\nb: 1\nc: 1\nd: 1\n",
        b"n: \xFC\na: 2\nb: 1\nc: 1\nd: 1\n",
        b"n: \xFC\na: 1\nb: 1\nc: 1\nd: 2\n",
    ];
    let place = with_versions("latin", "c.yml", versions);
    let (code, shown) = place.git("merge theirs -m both");
    let expected = "ymlio: c.yml: the byte 0xFC is not UTF-8 (line 1, column 4), so git merges it line by line\n";
    assert!(
        code == 0 && shown.contains(expected) && !shown.contains("error"),
        "{shown}"
    );
    assert_eq!(
        fs::read(place.file("c.yml")).unwrap(),
        b"n: \xFC\na: 2\nb: 1\nc: 1\nd: 2\n"
    );
}

/// The branches were merged with each other before, so git merges their common versions first.
#[test]
fn the_merge_of_two_common_versions_is_not_mentioned() {
    for (name, ours, theirs) in [("same", "a: 4\n", "a: 4\n"), ("other", "a: 4\n", "a: 5\n")] {
        let place = with_versions(&format!("crossing-{name}"), "c.yml", [b"a: 1\n", b"a: 2\n", b"a: 3\n"]);
        place.git("merge -q theirs");
        place.write("c.yml", ours);
        place.git("commit -q -a -m ours");
        place.git("checkout -q theirs");
        place.git("merge -q ours~1");
        place.write("c.yml", theirs);
        place.git("commit -q -a -m theirs");
        place.git("checkout -q ours");
        let (code, shown) = place.git("merge theirs -m both");
        assert!(!shown.contains("no valid YAML"), "{shown}");
        if name == "same" {
            assert!(code == 0 && !shown.contains("ymlio"), "{shown}");
        } else {
            assert!(
                code == 1 && shown.matches("ymlio: c.yml: a conflict").count() == 1,
                "{shown}"
            );
            assert!(shown.contains("were merged with each other before"), "{shown}");
        }
    }
}

#[test]
fn a_message_is_short_and_has_one_line() {
    let deep = |last: &str| {
        let maps: String = (0..60)
            .map(|level| format!("{}level{level}:\n", "  ".repeat(level)))
            .collect();
        format!("{maps}{}a: {last}\n", "  ".repeat(60))
    };
    let (base, ours, theirs) = (deep("1"), deep("2"), deep("3"));
    let place = with_versions(
        "levels",
        "new\nline.yml",
        [base.as_bytes(), ours.as_bytes(), theirs.as_bytes()],
    );
    let (code, shown) = place.git("merge theirs -m both");
    let line = shown.lines().find(|line| line.starts_with("ymlio: ")).unwrap();
    assert!(
        code == 1 && line.starts_with("ymlio: new\\nline.yml: a conflict at level0.level1."),
        "{shown}"
    );
    assert!(line.ends_with("level59.a") && line.len() < 200, "{line}");
}

// ---- the settings

/// What git says about merging these files.
fn merges(place: &Place, files: &[&str]) -> Vec<String> {
    let arguments: Vec<&str> = ["check-attr", "-z", "merge", "--"]
        .into_iter()
        .chain(files.iter().copied())
        .collect();
    let output = place.run("git", &arguments);
    let answer = String::from_utf8_lossy(&output.stdout).into_owned();
    answer.split('\0').skip(2).step_by(3).map(String::from).collect()
}

#[test]
fn rules_of_the_project_count_for_later_files_too() {
    let place = Place::new("project-rules");
    let rules = "*.lock.yml -merge\nsecret*.yaml merge=binary\n*.txt merge=union\n";
    place.write(".gitattributes", rules);
    fs::create_dir_all(place.file("sub dir/deep")).unwrap();
    place.write("sub dir/.gitattributes", "*.yaml merge=union\n/only.yml -merge\n");
    place.write("a.lock.yml", "a: 1\n");
    place.git("add -A");
    place.git("commit -q -m one");
    let (code, shown) = place.ymlio("merge --install");
    assert!(code == 0 && shown.contains("\n  *.lock.yml -merge\n"), "{shown}");
    assert!(!shown.contains("*.txt"), "{shown}");
    let files = [
        "new.yml",
        "new.yaml",
        "a.lock.yml",
        "new.lock.yml",
        "secret1.yaml",
        "sub dir/deep/new.yaml",
        "sub dir/only.yml",
        "sub dir/deep/only.yml",
    ];
    let expected = ["ymlio", "ymlio", "unset", "unset", "binary", "union", "unset", "ymlio"];
    assert_eq!(merges(&place, &files), expected);
    assert!(place.ymlio("merge --install").1.contains("nothing was changed"));
    // the project changes its mind
    place.write(".gitattributes", "secret*.yaml !merge\nnew.yml merge=union\n");
    let (code, shown) = place.ymlio("merge --install");
    assert!(code == 0 && shown.contains("- *.lock.yml -merge"), "{shown}");
    let expected = ["union", "ymlio", "ymlio", "ymlio", "ymlio", "union", "unset", "ymlio"];
    assert_eq!(merges(&place, &files), expected);
}

#[test]
fn rules_of_the_person_win() {
    let place = Place::new("personal-rules");
    let attributes = place.folder.join("home/.config/git/attributes");
    fs::create_dir_all(attributes.parent().unwrap()).unwrap();
    // no line break at the end
    let own = "secret*.yaml -merge\n*.lock.yml merge=union";
    fs::write(&attributes, own).unwrap();
    let files = ["a.yml", "secret1.yaml", "a.lock.yml"];
    for option in ["", " --global"] {
        let (code, shown) = place.ymlio(&format!("merge --install{option}"));
        assert!(
            code == 0 && shown.contains("git uses ymlio now for *.yml and *.yaml"),
            "{shown}"
        );
        assert_eq!(merges(&place, &files), ["ymlio", "unset", "union"], "{option}");
        assert_eq!(place.ymlio(&format!("merge --uninstall{option}")).0, 0);
        assert_eq!(merges(&place, &files), ["unspecified", "unset", "union"]);
        assert_eq!(fs::read_to_string(&attributes).unwrap(), own);
    }
    // the rules of the project win against all of them
    assert_eq!(place.ymlio("merge --install --global").0, 0);
    place.write(".gitattributes", "*.yml merge=union\n");
    assert_eq!(merges(&place, &files), ["union", "unset", "union"]);
    fs::write(&attributes, "*.yml -merge\n*.yaml -merge\n").unwrap();
    let (code, shown) = place.ymlio("merge --install --global");
    assert!(
        code == 0 && shown.contains("does not use ymlio") && !shown.contains("git uses ymlio"),
        "{shown}"
    );
}

#[test]
fn the_file_that_git_really_reads_is_changed() {
    let place = Place::new("included");
    let home = place.folder.join("home");
    fs::write(home.join(".gitconfig"), "[include]\n\tpath = ~/shared.config\n").unwrap();
    fs::write(
        home.join("shared.config"),
        "[core]\n\tattributesFile = ~/shared.attributes\n",
    )
    .unwrap();
    fs::write(home.join("shared.attributes"), "*.png binary\n").unwrap();
    assert_eq!(place.ymlio("merge --install --global").0, 0);
    assert_eq!(merges(&place, &["a.yml", "b.yaml"]), ["ymlio", "ymlio"]);
    assert_eq!(place.ymlio("merge --uninstall --global").0, 0);
    assert_eq!(
        fs::read_to_string(home.join("shared.attributes")).unwrap(),
        "*.png binary\n"
    );
}

#[test]
fn without_ymlio_in_the_path_nothing_is_changed() {
    let place = Place::new("no-path");
    let before = place.read(".git/config");
    let real = env!("CARGO_BIN_EXE_ymlio");
    replace_program(&place, "exit 1");
    let (code, shown) = {
        let output = place.run(real, &["merge", "--install"]);
        (output.status.code(), String::from_utf8(output.stderr).unwrap())
    };
    assert!(code == Some(2) && shown.contains("PATH is another one"), "{shown}");
    fs::remove_file(place.folder.join("bin/ymlio")).unwrap();
    let output = place.run(real, &["merge", "--install"]);
    let shown = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.code() == Some(2) && shown.contains("no ymlio in PATH"),
        "{shown}"
    );
    assert_eq!(place.read(".git/config"), before);
    assert!(!place.file(".git/info/attributes").exists());
    // a small program that starts the real one is fine
    fs::write(
        place.folder.join("bin/ymlio"),
        format!("#!/bin/sh\nexec {real} \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(place.folder.join("bin/ymlio"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(place.ymlio("merge --install").0, 0);
}

#[test]
fn every_byte_comes_back() {
    use std::os::unix::ffi::OsStrExt;
    let place = Place::new("every-byte");
    let name = std::ffi::OsStr::from_bytes(b"latin\xFC.yml");
    place.write(".gitattributes", "*.yml merge=union\n");
    fs::write(place.file("work").with_file_name(name), "a: 1\n").unwrap();
    place.git("add -A");
    place.git("config merge.ymlio.recursive binary");
    let attributes = b"*.txt text\r\n\xFC.png binary";
    fs::write(place.file(".git/info/attributes"), attributes).unwrap();
    let settings = place.read(".git/config");
    assert_eq!(place.ymlio("merge --install").0, 0);
    let mut command = Command::new("git");
    command
        .args(["check-attr", "merge", "--"])
        .arg(name)
        .current_dir(place.file(""));
    let shown = command.env("PATH", &place.path).output().unwrap().stdout;
    assert!(
        shown.ends_with(b": merge: union\n"),
        "{}",
        String::from_utf8_lossy(&shown)
    );
    assert_eq!(place.ymlio("merge --uninstall").0, 0);
    assert_eq!(fs::read(place.file(".git/info/attributes")).unwrap(), attributes);
    assert_eq!(place.read(".git/config"), settings);
}

#[test]
fn nothing_is_changed_if_one_of_the_two_files_cannot_be_written() {
    let place = Place::new("read-only");
    let info = place.file(".git/info");
    fs::write(info.join("attributes"), "*.txt text\n").unwrap();
    let settings = place.read(".git/config");
    fs::set_permissions(&info, fs::Permissions::from_mode(0o555)).unwrap();
    let (code, shown) = place.ymlio("merge --install");
    fs::set_permissions(&info, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(code, 2, "{shown}");
    assert_eq!(place.read(".git/config"), settings);
    // the settings are locked, as by another git
    place.write(".git/config.lock", "");
    let (code, shown) = place.ymlio("merge --install");
    assert_eq!(code, 2, "{shown}");
    assert_eq!(place.read(".git/info/attributes"), "*.txt text\n");
    assert_eq!(place.read(".git/config"), settings);
}

#[test]
fn it_can_start_in_a_folder_with_other_rules_and_without_rules_of_the_person() {
    let place = Place::new("subfolder");
    place.write(".gitattributes", "changes/*.yml merge=union\n");
    place.git("config core.attributesFile ");
    let home = place.folder.join("home");
    fs::write(home.join(".gitconfig"), "[core]\n\tattributesFile =\n").unwrap();
    let folder = place.file("changes");
    fs::create_dir(&folder).unwrap();
    let output = place.run("sh", &["-c", "cd changes && ymlio merge --install"]);
    let shown = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success() && shown.contains("git uses ymlio now for *.yml and *.yaml"),
        "{shown}"
    );
    assert_eq!(
        merges(&place, &["a.yml", "changes/a.yml", "changes/a.yaml"]),
        ["ymlio", "union", "ymlio"]
    );
    // for all repositories there is no file that git would read
    let (code, shown) = place.ymlio("merge --install --global");
    assert!(code == 2 && shown.contains("core.attributesFile"), "{shown}");
}

#[test]
fn an_older_line_is_replaced() {
    let place = Place::new("older-line");
    place.run("git", &["config", "merge.ymlio.driver", "ymlio merge --git %O %A %B"]);
    let (code, shown) = place.ymlio("merge --install");
    assert!(
        code == 0 && shown.contains("- \tdriver = ymlio merge --git %O %A %B\n"),
        "{shown}"
    );
    assert!(place.read(".git/config").contains("-o %A.new"));
}

#[test]
fn outside_of_a_repository_the_settings_need_another_place() {
    let place = Place::new("outside");
    fs::remove_dir_all(place.file(".git")).unwrap();
    let output = Command::new(place.folder.join("bin/ymlio"))
        .args(["merge", "--install"])
        .current_dir(place.folder.join("work"))
        .env("GIT_CEILING_DIRECTORIES", &place.folder)
        .env("TMPDIR", place.folder.join("temp"))
        .output()
        .unwrap();
    let shown = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.code() == Some(2) && shown.contains("--global"), "{shown}");
}
