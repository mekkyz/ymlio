//! git calls ymlio when it merges, rebases, picks a commit or takes a stash back.

use super::{API, Place, WEB, WEB_AND_API};

const BASE: &str = "a: 1\nb: 1\n";
const OURS: &str = "a: 2\nb: 1\n";
const THEIRS: &str = "a: 1\nb: 2\n";
const MERGED: &str = "a: 2\nb: 2\n";
/// git has a conflict here, and the lines of both sides are complete.
const BOTH: &str = "a: 2\nb: 1\n=======\na: 1\nb: 2\n";

/// git joins these two without a conflict, and the key n is there twice.
const LONG: &str = "a: 1\nb: 1\nc: 1\nd: 1\ne: 1\n";

fn double() -> Place {
    let (ours, theirs) = (LONG.replace("a: 1\n", "a: 1\nn: 1\n"), format!("{LONG}n: 2\n"));
    Place::with_branches("f.yml", LONG, &ours, &theirs)
}

#[test]
fn neighbours_are_joined_also_with_an_odd_name() {
    let name = if cfg!(windows) {
        "it's a $file (1) ä.yaml"
    } else {
        "it's a \"file\" $x `y` (1) ä.yaml"
    };
    let place = Place::with_branches(name, BASE, OURS, THEIRS);
    let ran = place.git(&["merge", "other", "-m", "both"]);
    let told = format!("{name}: solved a conflict of git, all changes are in the file: a (ours), b (theirs)\n");
    assert!(ran.messages.contains(&told), "{}", ran.messages);
    ran.says(0, &[]);
    assert_eq!((place.0.read(name).as_str(), place.unmerged().as_str()), (MERGED, ""));
    let names: Vec<String> = place
        .0
        .names()
        .into_iter()
        .filter(|name| !name.starts_with(".git"))
        .collect();
    assert_eq!(names, [name]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_in_an_old_encoding_does_not_matter() {
    use std::os::unix::ffi::OsStrExt;
    let place = Place::with_branches("f.yml", BASE, OURS, THEIRS);
    let branch = std::ffi::OsStr::from_bytes(b"gr\xFC\xDFe");
    let run = |arguments: &[&str]| place.0.command_of("git", arguments).arg(branch).output().unwrap();
    run(&["branch", "-m", "other"]);
    let output = run(&["merge", "-q", "-m", "both"]);
    let messages = String::from_utf8_lossy(&output.stderr);
    assert!(messages.contains("solved a conflict of git"), "{messages}");
    assert_eq!(place.0.read("f.yml"), MERGED);
}

/// git asks for a merge of the text with the marks that it has kept from the last time.
#[test]
fn a_solution_that_git_knows_already_is_no_mistake() {
    let place = Place::with_branches(
        "f.yml",
        LONG,
        &LONG.replace("a: 1", "a: 2"),
        &LONG.replace("a: 1", "a: 3"),
    );
    place.git(&["config", "rerere.enabled", "true"]).says(0, &[]);
    place.git(&["merge", "other"]).says(1, &[]);
    place.0.write("f.yml", &LONG.replace("a: 1", "a: 5"));
    place.commit("both");
    place.git(&["reset", "-q", "--hard", "HEAD~1"]).says(0, &[]);
    place
        .0
        .write("f.yml", &LONG.replace("a: 1", "a: 2").replace("e: 1", "e: 9"));
    place.commit("more");
    let ran = place.git(&["merge", "other"]);
    ran.says(1, &["Resolved 'f.yml' using previous resolution"]);
    assert_eq!(
        place.0.read("f.yml"),
        LONG.replace("a: 1", "a: 5").replace("e: 1", "e: 9")
    );
    assert!(!ran.messages.contains("could not check"), "{}", ran.messages);
}

/// A person can hear of ymlio when the merge has stopped already.
#[test]
fn a_file_with_marks_can_be_merged_again() {
    let place = Place::with_branches("k8s/f.yml", BASE, OURS, THEIRS);
    place.0.run(&["merge", "--uninstall"]).says(0, &[]);
    place.git(&["merge", "other"]).says(1, &[]);
    // it takes back what somebody has repaired by hand
    let told = "if you have repaired nothing in it yet, this can take both changes: \
                ymlio merge --install && git checkout -m k8s/f.yml";
    let ran = place.0.run(&["get", "k8s/f.yml", "a"]);
    ran.says(
        2,
        &["git left a conflict in this file that nobody has solved yet", told],
    );
    let marked = "{\n  \"a\": 1,\n<<<<<<< ours\n  \"b\": 2\n=======\n  \"b\": 3\n>>>>>>> theirs\n}\n";
    for (name, command) in [
        ("f.json", "ymlio merge --install --json && git checkout -m f.json"),
        ("package-lock.json", ""),
        (".babelrc", ""),
    ] {
        place.0.write(name, marked);
        let ran = place.0.run(&["get", name, "a"]);
        ran.says(
            2,
            &["git left a conflict in this file that nobody has solved yet", command],
        );
        assert_eq!(
            ran.messages.contains("--install"),
            !command.is_empty(),
            "{}",
            ran.messages
        );
    }
    place.0.run(&["merge", "--install"]).says(0, &[]);
    place
        .git(&["checkout", "-m", "k8s/f.yml"])
        .says(0, &["solved a conflict of git"]);
    assert_eq!(place.0.read("k8s/f.yml"), MERGED);
}

#[test]
fn a_conflict_looks_as_always() {
    let place = Place::with_branches("f.yml", BASE, OURS, "a: 3\nb: 1\n");
    let ran = place.git(&["merge", "other"]);
    ran.says(1, &[]);
    assert!(ran.output.contains("CONFLICT (content): Merge conflict in f.yml"));
    assert!(!ran.messages.contains("f.yml"), "{}", ran.messages);
    // a git before 2.44 does not tell the names of the branches
    let text = place
        .0
        .read("f.yml")
        .replace("HEAD", "ours")
        .replace(">>> other", ">>> theirs");
    assert_eq!(text, "<<<<<<< ours\na: 2\n=======\na: 3\n>>>>>>> theirs\nb: 1\n");
    assert_eq!(place.unmerged(), "f.yml\n");
    place.git(&["merge", "--abort"]).says(0, &[]);
    assert_eq!(place.0.read("f.yml"), OURS);
}

#[test]
fn the_settings_and_attributes_about_marks_count() {
    let place = Place::with_branches("f.yml", BASE, OURS, "a: 3\nb: 1\n");
    place.git(&["config", "merge.conflictStyle", "diff3"]).says(0, &[]);
    place.0.write(".git/info/attributes", "f.yml conflict-marker-size=10\n");
    place.git(&["merge", "other"]).says(1, &[]);
    let text = place.0.read("f.yml");
    assert!(
        text.starts_with("<<<<<<<<<< ") && text.contains("\n|||||||||| "),
        "{text}"
    );
    assert!(text.contains("\na: 1\n==========\na: 3\n>>>>>>>>>> "), "{text}");
}

#[test]
fn a_mistake_of_git_stops_the_merge() {
    let place = double();
    let ran = place.git(&["merge", "other"]);
    let told = "f.yml: git joined the lines, but the key n is there twice (lines 2 and 7)\n";
    ran.says(
        1,
        &[told, "  repair the file or leave it as it is, then: git add f.yml\n"],
    );
    assert_eq!(place.unmerged(), "f.yml\n");
    assert_eq!(place.0.read("f.yml"), LONG.replace("a: 1\n", "a: 1\nn: 1\n") + "n: 2\n");
    place.git(&["add", "f.yml"]).says(0, &[]);
    place.git(&["commit", "-q", "-m", "done"]).says(0, &[]);

    let place = double();
    place.git(&["rebase", "other"]).says(1, &[told]);
    place.git(&["add", "f.yml"]).says(0, &[]);
    place.git(&["rebase", "--continue"]).says(0, &[]);
    assert_eq!(place.git(&["log", "--format=%s"]).output, "ours\ntheirs\nbase\n");
}

/// git gives the name from the top folder of the repository.
#[test]
fn the_command_for_a_repaired_file_works_in_a_folder() {
    let place = Place::with_branches(
        "k8s/f.yml",
        LONG,
        &LONG.replace("a: 1\n", "a: 1\nn: 1\n"),
        &format!("{LONG}n: 2\n"),
    );
    let ran = place.git(&["-C", "k8s", "merge", "other"]);
    ran.says(
        1,
        &["  repair the file or leave it as it is, then: git add :/k8s/f.yml\n"],
    );
    place.git(&["-C", "k8s", "add", ":/k8s/f.yml"]).says(0, &[]);
    assert_eq!(place.unmerged(), "");
}

#[test]
fn every_command_that_merges_uses_it() {
    for command in [
        &["rebase", "other"][..],
        &["cherry-pick", "other"],
        &["merge", "--squash", "other"],
    ] {
        let place = Place::with_branches("f.yml", BASE, OURS, THEIRS);
        place.git(command).says(0, &["solved a conflict of git"]);
        assert_eq!(place.0.read("f.yml"), MERGED, "{command:?}");
    }
    let place = Place::with_branches("f.yml", BASE, OURS, THEIRS);
    place.git(&["checkout", "-q", "main~1"]).says(0, &[]);
    place.0.write("f.yml", THEIRS);
    place.git(&["stash", "-q"]).says(0, &[]);
    place.git(&["checkout", "-q", "main"]).says(0, &[]);
    place.git(&["stash", "pop"]).says(0, &["solved a conflict of git"]);
    assert_eq!(place.0.read("f.yml"), MERGED);
}

const TSCONFIG: &str = "{\n  // for the browser\n  \"target\": \"es2020\",\n  \"strict\": false\n}\n";

#[test]
fn json_is_merged_with_its_commas_and_comments() {
    let ours = TSCONFIG.replace("false\n", "false,\n  \"jsx\": \"react\" // old\n");
    let theirs = TSCONFIG.replace("false", "true");
    let merged = ours.replace("false", "true");
    for name in ["tsconfig.json", ".vscode/settings.json", "a.jsonc"] {
        let place = Place::with_branches(name, TSCONFIG, &ours, &theirs);
        place.git(&["merge", "other"]).says(1, &[]);
        assert_eq!(place.unmerged(), format!("{name}\n"));
        place.git(&["merge", "--abort"]).says(0, &[]);
        place.0.run(&["merge", "--install", "--json"]).says(0, &[]);
        let told =
            format!("{name}: solved a conflict of git, all changes are in the file: strict (theirs), jsx (ours)\n");
        place.git(&["merge", "other"]).says(0, &[&told]);
        assert_eq!(place.0.read(name), merged);
    }
}

#[test]
fn a_file_that_a_program_writes_is_left_to_git() {
    let ours = TSCONFIG.replace("es2020", "es2021");
    let theirs = TSCONFIG.replace("false", "true");
    let place = Place::with_branches("package-lock.json", TSCONFIG, &ours, &theirs);
    place.0.run(&["merge", "--install", "--json"]).says(0, &[]);
    place.git(&["merge", "other"]).says(1, &[]);
    assert_eq!(place.unmerged(), "package-lock.json\n");
    // git asks ymlio about them if somebody has turned the rule around
    place.git(&["merge", "--abort"]).says(0, &[]);
    place
        .0
        .write(".git/info/attributes", "package-lock.json merge=ymlio-json\n");
    place.git(&["merge", "other"]).says(1, &[]);
    assert!(place.0.read("package-lock.json").contains("\n=======\n"));
    // an option about the content counts, because ymlio is not asked
    place.git(&["merge", "--abort"]).says(0, &[]);
    place.0.write(".git/info/attributes", "");
    place.git(&["merge", "-X", "theirs", "other"]).says(0, &[]);
}

#[test]
fn a_file_without_a_base_and_binary_data_stay_a_conflict() {
    let place = Place::with_branches("other.txt", "1\n1\n1\n1\n", "2\n1\n1\n1\n", "1\n1\n1\n3\n");
    place.0.write("new.yml", BASE);
    place.commit("ours has a new file");
    place.git(&["checkout", "-q", "other"]).says(0, &[]);
    place.0.write("new.yml", THEIRS);
    place.commit("theirs has it too");
    place.git(&["checkout", "-q", "main"]).says(0, &[]);
    place.git(&["merge", "other"]).says(1, &[]);
    assert_eq!(place.unmerged(), "new.yml\n");
    assert!(place.0.read("new.yml").contains("\nb: 1\n=======\nb: 2\n>>>>>>> "));

    let place = Place::with_branches("f.yml", "k\0b\n", "k\0a\n", "k\0c\n");
    place
        .git(&["merge", "other"])
        .says(1, &["f.yml: this is binary data, so nothing was merged"]);
    assert_eq!(
        (place.0.read("f.yml").as_str(), place.unmerged().as_str()),
        ("k\0a\n", "f.yml\n")
    );
}

/// Takes ymlio out of PATH.
fn without_ymlio(place: &mut Place) {
    let folder = std::path::Path::new(env!("CARGO_BIN_EXE_ymlio")).parent().unwrap();
    let search = std::env::var_os("PATH").unwrap();
    let folders = std::env::split_paths(&search).filter(|other| other != folder && !other.join("ymlio").exists());
    let search = std::env::join_paths(folders).unwrap();
    place.0.set("PATH", search.to_str().unwrap());
}

#[test]
fn without_ymlio_git_merges_the_lines() {
    let mut place = Place::with_branches("f.yml", BASE, OURS, THEIRS);
    without_ymlio(&mut place);
    let ran = place.git(&["merge", "other"]);
    ran.says(1, &["f.yml: ymlio is not in PATH, so git merged this file alone\n"]);
    assert!(place.0.read("f.yml").contains(BOTH), "{}", ran.messages);
    assert_eq!(place.unmerged(), "f.yml\n");
}

#[test]
fn a_new_block_above_a_changed_one_is_joined_as_git_does_it() {
    let place = Place::with_branches("f.yml", WEB, &WEB.replace("s: 1\n  m", "s: 9\n  m"), API);
    place.git(&["merge", "other"]).says(0, &[]);
    let joined = place.0.read("f.yml");
    place.0.run(&["merge", "--uninstall"]).says(0, &[]);
    place.git(&["reset", "-q", "--hard", "HEAD~1"]).says(0, &[]);
    place.git(&["merge", "other"]).says(0, &[]);
    // a git before 2.34 changes another block
    assert_eq!(place.0.read("f.yml"), joined);

    let mut place = Place::with_branches("f.yml", WEB, &WEB.replace("s: 1\n  m", "s: 9\n  m"), API);
    without_ymlio(&mut place);
    place.0.write("a", "");
    let ran = place.git(&["merge-file", "-p", "--diff-algorithm=histogram", "a", "a", "a"]);
    // a git before 2.44 could join other lines
    if ran.code == 129 {
        place.git(&["merge", "other"]).says(1, &[]);
        assert_eq!(place.unmerged(), "f.yml\n");
    } else {
        place.git(&["merge", "other"]).says(0, &[]);
        assert_eq!(place.0.read("f.yml"), WEB_AND_API);
    }
}

#[test]
fn git_shows_what_was_not_checked_and_what_both_sides_changed() {
    let place = Place::with_branches("f.yml", WEB, &WEB.replace("s: 1\n  m", "s: 9\n  m"), API);
    let told = "f.yml: git joined the lines, and ymlio could not check them: the base is a template\n";
    place.git(&["merge", "other"]).says(0, &[told]);
    let block = |name: &str, memory: usize| format!("{name}:\n  image: x\n  port: 1\n  memory: {memory}\n");
    let place = Place::with_branches("f.yml", &block("web", 1), &block("page", 1), &block("web", 2));
    let told = "f.yml: git joined the lines, have a look: web is gone on one side, and what the other side changed in it is in page now\n";
    place.git(&["merge", "other"]).says(0, &[told]);
    assert_eq!(place.0.read("f.yml"), block("page", 2));
    // nothing to say, so nothing is said
    let place = Place::with_branches(
        "f.yml",
        LONG,
        &LONG.replace("a: 1", "a: 2"),
        &LONG.replace("e: 1", "e: 2"),
    );
    let ran = place.git(&["merge", "other"]);
    ran.says(0, &[]);
    assert!(!ran.messages.contains("f.yml"), "{}", ran.messages);
}

#[cfg(unix)]
#[test]
fn whatever_happens_to_ymlio_git_gets_a_whole_file() {
    for script in [
        "printf 'a: 2' > \"$3\"; exit 101",
        "printf 'a: 2' > \"$3\"; kill -9 $$",
        "exit 0",
        "exit 1",
        "exit 255",
        "kill -9 $PPID",
    ] {
        let mut place = Place::with_branches("f.yml", BASE, OURS, THEIRS);
        place.with_program("ymlio", script);
        let ran = place.git(&["merge", "other"]);
        assert_ne!(ran.code, 0, "{script}");
        let text = place.0.read("f.yml");
        let is_whole = text.contains(BOTH) || text == OURS;
        assert!(is_whole, "{script}: {text}");
        let left: Vec<String> = place
            .0
            .names()
            .into_iter()
            .filter(|name| name.ends_with(".new"))
            .collect();
        assert!(left.is_empty(), "{script}: {left:?}");
    }
}

/// Neither of the two programs can write a whole file.
#[cfg(unix)]
#[test]
fn on_a_full_disk_the_file_stays_ours() {
    let lines = |first: &str, last: &str| {
        let middle: String = (0..2000).map(|number| format!("k{number}: 1\n")).collect();
        format!("{first}{middle}{last}")
    };
    let ours = lines("a: 2\nb: 1\n", "c: 1\n");
    for has_ymlio in [true, false] {
        let mut place = Place::with_branches("f.yml", &lines(BASE, "c: 1\n"), &ours, &lines(THEIRS, "c: 2\n"));
        if !has_ymlio {
            without_ymlio(&mut place);
        }
        let driver = place.git(&["config", "merge.ymlio.driver"]).output;
        for (name, version) in [(".base", "main~1"), (".ours", "main"), (".theirs", "other")] {
            place
                .0
                .write(name, &place.git(&["show", &format!("{version}:f.yml")]).output);
        }
        let values = [
            ("%O", ".base"),
            ("%A", ".ours"),
            ("%B", ".theirs"),
            ("%L", "7"),
            ("%P", "'f.yml'"),
        ];
        let call = values
            .iter()
            .fold(driver, |call, (name, value)| call.replace(name, value));
        // half of a file, in blocks of 512 or 1024 bytes
        let script = format!("trap '' XFSZ; ulimit -f 8; {call}");
        let output = place.0.command_of("sh", &["-c", &script]).output().unwrap();
        let messages = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{messages}");
        assert!(
            messages.contains("f.yml: nothing was merged, so the file is still ours\n"),
            "{messages}"
        );
        assert_eq!(place.0.read(".ours"), ours);
        assert!(!place.0.path(".ours.new").exists());
    }
}

/// Two branches that were merged with each other have two common versions, and git merges these first.
#[cfg(unix)]
#[test]
fn the_merge_of_two_common_versions_is_left_to_git() {
    let mut place = Place::with_branches(
        "f.yml",
        LONG,
        &LONG.replace("a: 1", "a: 2"),
        &LONG.replace("a: 1", "a: 3"),
    );
    let calls = place.0.home().join("calls");
    place.with_program(
        "ymlio",
        &format!(
            "echo called >> '{}'\nexec '{}' \"$@\"",
            calls.display(),
            env!("CARGO_BIN_EXE_ymlio")
        ),
    );
    for name in ["x", "y"] {
        let from = if name == "x" { "main" } else { "other" };
        place.git(&["branch", name, from]).says(0, &[]);
    }
    for (branch, other, value) in [("x", "other", "a: 2"), ("y", "main", "a: 3")] {
        place.git(&["checkout", "-q", branch]).says(0, &[]);
        place.git(&["merge", other]).says(1, &[]);
        place.0.write("f.yml", &LONG.replace("a: 1", value));
        place.commit("both");
    }
    std::fs::remove_file(&calls).unwrap();
    place.git(&["merge", "x"]).says(1, &[]);
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "called\n");
    assert!(place.0.read("f.yml").contains("\na: 3\n=======\na: 2\n"));
}
