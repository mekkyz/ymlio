//! `ymlio merge BASE OURS THEIRS`.

use super::{API, Place, Ran, WEB, WEB_AND_API};
use std::fs;

const BASE: &str = "tag: 1\nreplicas: 1\nmemory: 128Mi\n";
const OURS: &str = "tag: 2 # tested\nreplicas: 1\nmemory: 128Mi\n";
const THEIRS: &str = "tag: 1\nreplicas: 3\nmemory: 128Mi\nport: 80\n";
const MERGED: &str = "tag: 2 # tested\nreplicas: 3\nmemory: 128Mi\nport: 80\n";
const TOLD: &str =
    "solved a conflict of git, all changes are in the file: tag (ours), replicas (theirs), port (theirs)\n";

fn place() -> Place {
    Place::new(&[("base.yml", BASE), ("ours.yml", OURS), ("theirs.yml", THEIRS)])
}

#[test]
fn the_result_goes_to_the_output_and_the_words_to_the_messages() {
    let place = place();
    let ran = place.0.run(&["merge", "base.yml", "ours.yml", "theirs.yml"]);
    ran.expect(0, MERGED, &[]);
    assert_eq!(ran.messages, format!("ours.yml: {TOLD}"));
    let ran = place.0.run_with(BASE, &["merge", "-", "ours.yml", "theirs.yml"]);
    ran.expect(0, MERGED, &[TOLD]);
    let ran = place.0.run_with(OURS, &["merge", "base.yml", "-", "theirs.yml"]);
    ran.expect(0, MERGED, &["standard input: solved a conflict of git"]);
}

#[test]
fn the_result_can_replace_ours_or_be_a_new_file() {
    let place = place();
    let run = |output: &str| {
        place
            .0
            .run(&["merge", "base.yml", "ours.yml", "theirs.yml", "-o", output])
    };
    run("new.yml").expect(0, "", &[TOLD, "created new.yml"]);
    assert_eq!(place.0.read("new.yml"), MERGED);
    run("theirs.yml").expect(2, "", &["theirs.yml exists, so it stays as it is"]);
    assert_eq!(place.0.read("theirs.yml"), THEIRS);
    run("./ours.yml").expect(0, "", &[TOLD, "changed ./ours.yml"]);
    assert_eq!(place.0.read("ours.yml"), MERGED);
    assert_eq!(place.0.names(), ["base.yml", "new.yml", "ours.yml", "theirs.yml"]);
}

#[test]
fn a_conflict_has_the_marks_of_git_and_a_reason() {
    let place = place();
    place.0.write("theirs.yml", "tag: 3\nreplicas: 1\nmemory: 128Mi\n");
    let marked = "<<<<<<< ours.yml\ntag: 2 # tested\n=======\ntag: 3\n>>>>>>> theirs.yml\nreplicas: 1\nmemory: 128Mi\n";
    let ran = place.0.run(&["merge", "base.yml", "ours.yml", "theirs.yml"]);
    ran.expect(
        1,
        marked,
        &["ours.yml: a conflict is left: both sides changed tag (line 1 of the base)\n"],
    );
    let ran = place
        .0
        .run(&["merge", "base.yml", "ours.yml", "theirs.yml", "-o", "ours.yml"]);
    ran.expect(1, "", &["changed ours.yml, look for <<<<<<< in it"]);
    assert_eq!(place.0.read("ours.yml"), marked);
}

/// On macOS, `/dev/stdin` is the standard input of git for git.
#[cfg(unix)]
#[test]
fn the_name_of_standard_input_works_too() {
    let list = "l:\n- a\n- b\n- c\n- d\n";
    let (ours, theirs) = (list.replace("- a", "- x"), list.replace("- d", "- y"));
    let search = std::env::var("PATH").unwrap();
    for name in ["base.yml", "ours.yml", "theirs.yml"] {
        let mut place = Place::new(&[("base.yml", list), ("ours.yml", &ours), ("theirs.yml", &theirs)]);
        // git may not get the file behind it, because only Linux knows its name
        let script = format!("case \"$*\" in *merge-file*/{name}*) exit 255;; esac\nPATH='{search}' exec git \"$@\"");
        place.with_program("git", &script);
        let input = fs::File::open(place.0.path(name)).unwrap();
        let names = ["base.yml", "ours.yml", "theirs.yml"].map(|one| if one == name { "/dev/stdin" } else { one });
        let arguments = [&["merge"], &names[..]].concat();
        let output = place.0.command(&arguments).stdin(input).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "l:\n- x\n- b\n- c\n- y\n",
            "{name}: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(unix)]
#[test]
fn an_empty_answer_of_git_is_no_result() {
    let mut place = Place::new(&[]);
    let script = "case \"$1\" in version) echo git version 2.50.0;; config) exit 1;; esac";
    place.with_program("git", script);
    // ymlio does not look at the lines of a template itself
    let base = "{{ x }}\na: 1\nb: 1\n";
    let ran = run(
        &place,
        base,
        &base.replace("a: 1", "a: 2"),
        &base.replace("b: 1", "b: 2"),
    );
    ran.expect(2, "", &["git gave back an empty file"]);
    place.with_program("git", &script.replace(" esac", " merge-file) exit 255;; esac"));
    let ran = run(
        &place,
        base,
        &base.replace("a: 1", "a: 2"),
        &base.replace("b: 1", "b: 2"),
    );
    ran.expect(2, "", &["git stopped and did not say why (exit status: 255)"]);
}

#[test]
fn nothing_is_merged_if_a_pipe_was_empty() {
    let place = place();
    place.0.write("ours.yml", BASE);
    let ran = place
        .0
        .run_with("", &["merge", "base.yml", "ours.yml", "-", "-o", "ours.yml"]);
    ran.expect(2, "", &["standard input is empty, so nothing was merged"]);
    assert_eq!(place.0.read("ours.yml"), BASE);
    place.0.write("empty.yml", "");
    let ran = place.0.run_with("", &["merge", "empty.yml", "-", "empty.yml"]);
    ran.expect(0, "", &["nobody changed anything"]);
}

/// git gets a copy of what comes from a pipe.
#[cfg(target_os = "linux")]
#[test]
fn a_stopped_merge_leaves_no_copy() {
    let mut place = place();
    let folder = place.0.home().join("copies");
    fs::create_dir(&folder).unwrap();
    place.0.set("TMPDIR", folder.to_str().unwrap());
    let search = std::env::var("PATH").unwrap();
    let script = format!("case $1 in merge-file) kill -TERM $PPID; sleep 0.2;; esac\nPATH='{search}' exec git \"$@\"");
    place.with_program("git", &script);
    let ran = place
        .0
        .run_with(BASE, &["merge", "-", "ours.yml", "theirs.yml", "-o", "ours.yml"]);
    ran.expect(2, "", &["stopped"]);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    assert_eq!(place.0.read("ours.yml"), OURS);
}

#[test]
fn a_mistake_of_git_is_named() {
    let place = place();
    place.0.write("base.yml", "a: 1\nb: 1\nc: 1\nd: 1\n");
    place.0.write("ours.yml", "n: 1\na: 1\nb: 1\nc: 1\nd: 1\n");
    place.0.write("theirs.yml", "a: 1\nb: 1\nc: 1\nd: 1\nn: 2\n");
    let ran = place.0.run(&["merge", "base.yml", "ours.yml", "theirs.yml"]);
    ran.expect(1, "n: 1\na: 1\nb: 1\nc: 1\nd: 1\nn: 2\n", &[]);
    let told = "ours.yml: git joined the lines, but the key n is there twice (lines 1 and 6)\n";
    assert_eq!(ran.messages, told);
}

#[test]
fn json_is_known_by_one_of_the_names() {
    let base = "{\n  \"a\": 1, // one\n  \"b\": 1\n}\n";
    let (ours, theirs) = (
        base.replace("1, // one", "2, // two"),
        base.replace("1\n}", "1,\n  \"c\": 1\n}"),
    );
    let theirs = theirs.replace("\"b\": 1", "\"b\": 3");
    let merged = "{\n  \"a\": 2, // two\n  \"b\": 3,\n  \"c\": 1\n}\n";
    let told = "solved a conflict of git, all changes are in the file: a (ours), b (theirs), c (theirs)";
    let place = Place::new(&[]);
    for names in [
        ["base", "tsconfig.json", "theirs"],
        ["base", "ours", "a.jsonc"],
        [".vscode/settings.json", "ours", "theirs"],
        ["base", "ours", "theirs"],
    ] {
        for (name, text) in names.iter().zip([base, ours.as_str(), theirs.as_str()]) {
            place.0.write(name, text);
        }
        place
            .0
            .run(&["merge", names[0], names[1], names[2]])
            .expect(0, merged, &[told]);
    }
    for (version, text) in [("base", base), ("ours", &ours), ("theirs", &theirs)] {
        place.0.write("package-lock.json", text);
        let names = ["base", "ours", "theirs"].map(|name| if name == version { "package-lock.json" } else { name });
        let ran = place.0.run(&["merge", names[0], names[1], names[2]]);
        let told = "a conflict is left: a program writes this file, so let it do that again\n";
        ran.says(1, &[told]);
        assert!(ran.output.contains("\n=======\n"));
    }
}

#[test]
fn a_file_that_only_one_side_changed_is_taken_as_it_is() {
    let place = Place::new(&[]);
    let broken: &[u8] = b"a: [1\xFF\n\tb: \"\n";
    for (name, content) in [
        ("base.yml", &b"a: 1\n"[..]),
        ("ours.yml", b"a: 1\n"),
        ("theirs.yml", broken),
    ] {
        fs::write(place.0.path(name), content).unwrap();
    }
    for (ours, theirs, told) in [
        ("ours.yml", "theirs.yml", "only theirs changed something"),
        ("theirs.yml", "ours.yml", "only ours changed something"),
        ("theirs.yml", "theirs.yml", "both sides are the same"),
    ] {
        let output = place.0.command(&["merge", "base.yml", ours, theirs]).output().unwrap();
        assert_eq!((output.status.code(), output.stdout.as_slice()), (Some(0), broken));
        assert!(String::from_utf8_lossy(&output.stderr).contains(told));
    }
    place
        .0
        .run(&["merge", "base.yml", "ours.yml", "base.yml"])
        .expect(0, "a: 1\n", &["nobody changed anything"]);
}

#[test]
fn a_file_with_other_bytes_gets_the_answer_of_git() {
    let place = Place::new(&[]);
    let write = |name: &str, content: &[u8]| fs::write(place.0.path(name), content).unwrap();
    write("base.yml", b"n: \xFC\na: 1\nb: 1\nc: 1\nd: 1\n");
    write("ours.yml", b"n: \xFC\na: 2\nb: 1\nc: 1\nd: 1\n");
    write("theirs.yml", b"n: \xFC\na: 1\nb: 1\nc: 1\nd: 2\n");
    let run = || {
        place
            .0
            .command(&["merge", "base.yml", "ours.yml", "theirs.yml"])
            .output()
            .unwrap()
    };
    let output = run();
    assert_eq!(
        (output.status.code(), output.stdout),
        (Some(0), b"n: \xFC\na: 2\nb: 1\nc: 1\nd: 2\n".to_vec())
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("could not check them: it is not UTF-8 text"));
    write("theirs.yml", b"n: \xFC\na: 3\nb: 1\nc: 1\nd: 1\n");
    let output = run();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.starts_with(b"n: \xFC\n<<<<<<< ours.yml\na: 2\n"));
    write("theirs.yml", b"n: \0\n");
    let output = run();
    assert_eq!(
        (output.status.code(), output.stdout),
        (Some(1), fs::read(place.0.path("ours.yml")).unwrap())
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("this is binary data, so nothing was merged"));
}

#[test]
fn wrong_use_changes_nothing() {
    let mut place = place();
    let before = place.0.all();
    for (arguments, messages) in [
        (vec!["merge"], vec!["BASE is missing"]),
        (vec!["merge", "base.yml", "ours.yml"], vec!["THEIRS is missing"]),
        (
            vec!["merge", "-", "-", "ours.yml"],
            vec!["only one of the three files can be standard input"],
        ),
        (
            vec!["merge", "bse.yml", "ours.yml", "theirs.yml"],
            vec!["there is no file bse.yml", "did you mean ymlio merge base.yml"],
        ),
        (vec!["merge", ".", "ours.yml", "theirs.yml"], vec![". is a folder"]),
        (
            vec!["merge", "--global"],
            vec!["--global needs --install or --uninstall"],
        ),
        (
            vec!["merge", "--install", "--uninstall"],
            vec!["use --install or --uninstall, not both"],
        ),
        (
            vec!["merge", "--install", "ours.yml"],
            vec!["\"ours.yml\" is one word too many"],
        ),
        (
            vec!["merge", "--git", "a", "b", "c", "7", "d"],
            vec!["-o FILE is missing"],
        ),
    ] {
        place.0.run(&arguments).expect(2, "", &messages);
    }
    place.0.set("PATH", place.0.path("").to_str().unwrap());
    let ran = place
        .0
        .run(&["merge", "base.yml", "ours.yml", "theirs.yml", "-o", "ours.yml"]);
    ran.expect(2, "", &["the program git is not installed"]);
    assert_eq!(place.0.all(), before);
}

/// `git merge-file` cannot compare lines as `git merge` does before 2.44. `more` is a part of the script in front of git.
#[cfg(unix)]
fn with_old_git(more: &str) -> Place {
    let mut place = Place::new(&[]);
    let search = std::env::var("PATH").unwrap();
    let script = format!(
        "case \"$*\" in merge-file*--diff-algorithm*) exit 129;; version) echo git version 2.40.0; exit;; {more} esac\n\
         PATH='{search}' exec git \"$@\""
    );
    place.with_program("git", &script);
    place
}

fn run(place: &Place, base: &str, ours: &str, theirs: &str) -> Ran {
    for (name, text) in [("base.yml", base), ("ours.yml", ours), ("theirs.yml", theirs)] {
        place.0.write(name, text);
    }
    place.0.run(&["merge", "base.yml", "ours.yml", "theirs.yml"])
}

#[cfg(unix)]
#[test]
fn an_old_git_joins_the_same_lines_as_a_new_one() {
    let place = with_old_git("");
    // an empty line in its output could have no blank
    place
        .git(&["config", "--global", "diff.suppressBlankEmpty", "true"])
        .says(0, &[]);
    let run = |base: &str, ours: &str, theirs: &str| run(&place, base, ours, theirs);
    let long = "{{ x }}\n\na: 1\nb: 1\nc: 1\nd: 1\n";
    let (ours, theirs) = (long.replace("a: 1", "a: 2"), long.replace("d: 1", "d: 2"));
    let joined = ours.replace("d: 1", "d: 2");
    run(long, &ours, &theirs).expect(0, &joined, &["could not check them: the base is a template"]);
    let changed = WEB.replace("s: 1\n  m", "s: 9\n  m");
    run(WEB, &changed, API).expect(0, WEB_AND_API, &["could not check them: the base is a template"]);
    let returns = |text: &str| text.replace('\n', "\r\n");
    run(&returns(WEB), &returns(&changed), &returns(API)).expect(0, &returns(WEB_AND_API), &[]);
    // git looks at the end of the files in another way if it is the same over more than 1024 bytes
    let block = |name: &str, cpu: usize| format!("{name}:\n  image: nginx\n  replicas: 1\n  memory: 1\n  cpu: {cpu}\n");
    for length in 960..1040 {
        let end = format!("notes: {}\n", "x".repeat(length));
        let ran = run(
            &format!("{{{{ x }}}}\n{}{end}", block("web", 1)),
            &format!("{{{{ x }}}}\n{}{}{end}", block("web", 1), block("api", 1)),
            &format!("{{{{ x }}}}\n{}{end}", block("web", 5)),
        );
        ran.says(1, &["a conflict is left"]);
    }
}

/// The script stands for a git of this version, and writes down how it is told to compare.
#[cfg(unix)]
#[test]
fn git_compares_the_lines_as_in_its_own_merge() {
    let search = std::env::var("PATH").unwrap();
    for (version, setting, algorithm) in [
        ("2.30.9", "patience", ""),
        ("2.45.0", "patience", "--diff-algorithm=histogram"),
        ("2.50.0 (Apple Git-155)", "", "--diff-algorithm=histogram"),
        ("2.51.2.windows.1", "patience", "--diff-algorithm=patience"),
        ("3.0.0", "myers", "--diff-algorithm=myers"),
        ("unknown", "", "--diff-algorithm=histogram"),
    ] {
        let mut place = place();
        let seen = place.0.home().join("seen");
        let script = format!(
            "case \"$1\" in version) echo 'git version {version}'; exit;; merge-file)\n\
             for word; do case $word in --diff*) printf %s $word;; esac; done > '{}'; echo; exit 0;; esac\n\
             PATH='{search}' exec git \"$@\"",
            seen.display()
        );
        place.with_program("git", &script);
        if !setting.is_empty() {
            place
                .git(&["config", "--global", "diff.algorithm", setting])
                .says(0, &[]);
        }
        place.0.run(&["merge", "base.yml", "ours.yml", "theirs.yml"]);
        assert_eq!(fs::read_to_string(&seen).unwrap(), algorithm, "{version}");
    }
}

/// `git merge` has a conflict in these files, and `git merge-file` before 2.44 has none.
#[cfg(unix)]
#[test]
fn a_conflict_that_an_old_git_hides_gets_its_marks() {
    let place = with_old_git("");
    // the memory of `old` would come to `new`
    let block = |name: &str, memory: usize| format!("{name}:\n  image: 1\n  memory: {memory}\n");
    let (web, old, new) = (block("web", 1), block("old", 1), block("new", 1));
    let (base, ours) = (format!("{{{{ x }}}}\n{web}{old}"), format!("{{{{ x }}}}\n{old}{new}"));
    let theirs = format!("{{{{ x }}}}\n{web}{}", block("old", 5));
    let ran = run(&place, &base, &ours, &theirs);
    ran.says(1, &["ours.yml: a conflict is left: the base is a template\n"]);
    let marked = "old:\n  image: 1\n<<<<<<< ours.yml\n  memory: 1\nnew:\n  image: 1\n  memory: 1\n=======\n  \
                  memory: 5\n>>>>>>> theirs.yml\n";
    assert_eq!(ran.output, format!("{{{{ x }}}}\n{marked}"));

    // a comment about `db` would come to `api`
    let base = "api:\n  replicas: 1\ndb:\n  replicas: 1\n";
    let ours = "cache:\n  replicas: 1\napi:\n  replicas: 1\n";
    let theirs = format!("{base}  # it is only read at night");
    for (style, middle) in [("merge", ""), ("diff3", "||||||| base.yml\ndb:\n  replicas: 1\n")] {
        place
            .git(&["config", "--global", "merge.conflictStyle", style])
            .says(0, &[]);
        let ran = run(&place, base, ours, &theirs);
        ran.says(1, &["ours.yml: a conflict is left: "]);
        let marked = format!(
            "{ours}<<<<<<< ours.yml\n{middle}=======\ndb:\n  replicas: 1\n  # it is only read at night\n>>>>>>> theirs.yml\n"
        );
        assert_eq!(ran.output, marked);
    }
}

#[test]
fn a_version_with_a_mistake_is_named_with_the_command_that_explains_it() {
    let place = Place::new(&[
        ("base.yml", "a: 1\npassword: abc\n"),
        ("my file.yml", "a: 1\npassword=hunter2\n"),
        ("theirs.yml", "a: 2\npassword: abc\n"),
    ]);
    let ran = place.0.run(&["merge", "base.yml", "my file.yml", "theirs.yml"]);
    ran.says(1, &[]);
    assert_eq!(
        ran.messages,
        "my file.yml: a conflict is left: ours has a mistake in line 2, ymlio lint 'my file.yml' explains it\n"
    );
    let ran = place
        .0
        .run_with("a: 1\npassword=hunter2\n", &["merge", "base.yml", "-", "theirs.yml"]);
    ran.says(1, &[]);
    assert_eq!(
        ran.messages,
        "standard input: a conflict is left: ours has a mistake in line 2\n"
    );
}

#[cfg(unix)]
#[test]
fn what_an_old_git_joins_without_a_comparison_is_a_conflict() {
    let place = with_old_git("*diff*) exit 0;;");
    let long = "{{ x }}\na: 1\nb: 1\nc: 1\nd: 1\n";
    let ran = run(
        &place,
        long,
        &long.replace("a: 1", "a: 2"),
        &long.replace("d: 1", "d: 2"),
    );
    let told = "a git before 2.44 can be wrong here, and ymlio could not check it: the base is a template";
    ran.says(1, &[told]);
}
