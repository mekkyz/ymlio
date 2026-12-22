//! Repositories that are incomplete, odd, large or hostile.

use super::*;

#[test]
fn a_copy_without_all_commits_says_where_it_ends() {
    let repository = Repository::new("shallow-origin");
    for (number, author) in ["Alice", "Bob", "Carol", "Dave"].iter().enumerate() {
        repository.commit(author, "change", &[("a.yml", &format!("a: {number}\nb: 1\n"))]);
    }
    let copy = repository.clone("shallow", &["--depth", "2"]);
    let report = ask(&copy, "a.yml", "a");
    assert_eq!(lines(&report), ["Dave changed a: 2 -> 3", "Carol present a: 2"]);
    assert!(
        report.notes[0].contains("does not have all commits"),
        "{:?}",
        report.notes
    );
    assert!(report.notes[0].contains(report.ends[0].id.get(..8).unwrap()));
    assert_eq!(lines(&ask(&copy, "a.yml", "b")), ["Carol present b: 1"]);
    // nothing is missing for a value that came later than the end
    copy.commit("Erin", "new", &[("a.yml", "a: 3\nb: 1\nc: 1\n")]);
    assert_eq!(ask(&copy, "a.yml", "c").notes, [""; 0]);
}

#[test]
fn a_copy_without_old_contents_says_so_and_gets_nothing() {
    let repository = Repository::new("partial-origin");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "second", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["config", "uploadpack.allowFilter", "true"]);
    let copy = repository.clone("partial", &["--filter=blob:none"]);
    let before = copy.list_files();
    let report = ask(&copy, "a.yml", "a");
    assert_eq!(lines(&report), ["Bob present a: 2"]);
    assert!(report.notes[0].contains("not in this copy"), "{:?}", report.notes);
    assert!(report.notes.len() == 1 && report.ends.is_empty());
    assert_eq!(copy.list_files(), before);
}

#[cfg(unix)]
#[test]
fn without_the_content_of_the_last_commit_the_disk_is_used() {
    let repository = Repository::new("missing-head");
    repository.commit("Alice", "first", &[("a.yml", "image: nginx:1\n")]);
    repository.commit("Bob", "second", &[("a.yml", "image: nginx:2\n")]);
    let missing = repository.git(&["rev-parse", "HEAD:a.yml"]);
    repository.remove_object(missing.trim());
    // git gives the same content the same id
    let expected = ["Bob changed image: nginx:1 -> nginx:2", "Alice added image: nginx:1"];
    expect(&repository, "a.yml", "image", &expected);
    assert_eq!(ask(&repository, "a.yml", "image").notes, [""; 0]);
    repository.write("a.yml", "image: nginx:3\n");
    let report = ask(&repository, "a.yml", "image");
    assert_eq!(lines(&report), ["nobody present image: nginx:3"]);
    assert!(table(&report).starts_with("on the disk "), "{}", table(&report));
    assert!(report.notes[0].contains("not in this copy"), "{:?}", report.notes);
}

#[cfg(unix)]
#[test]
fn a_commit_without_a_readable_author() {
    let repository = Repository::new("broken-author");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.commit_raw("NoMail", "NoMail", "wrong", &[("a.yml", "a: 2\n")]);
    repository.commit_raw(
        "Bob <b@example.org>",
        "Bob <b@example.org> 1767600000 +0000",
        "no time",
        &[("a.yml", "a: 3\n")],
    );
    let report = ask(&repository, "a.yml", "a");
    let expected = ["Bob changed a: 2 -> 3", "unknown changed a: 1 -> 2", "Alice added a: 1"];
    assert_eq!(lines(&report), expected);
    let text = table(&report);
    assert!(
        text.contains("\nunknown     ") && text.contains("  unknown  changed"),
        "{text}"
    );
    let json = read_json(&to_json(&report));
    let changes = json.get("changes").list();
    for key in ["author", "email", "date"] {
        assert_eq!(changes[1].get(key), &Json::Null, "{key}");
    }
    assert_eq!(
        (changes[0].get("author").text(), changes[0].get("date")),
        ("Bob", &Json::Null)
    );
}

#[test]
fn versions_that_are_no_yaml_are_skipped_and_counted() {
    let repository = Repository::new("broken");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "broken", &[("a.yml", "a: [2\nb: 1\n")]);
    repository.commit_bytes("Bob", "no text", "a.yml", b"\xFF\xFEa\0");
    repository.commit("Carol", "repaired", &[("a.yml", "a: 2\nb: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Carol changed a: 1 -> 2", "Alice added a: 1"]);
    assert_eq!(report.skipped.len(), 2);
    assert!(
        report.notes[0].starts_with("2 versions are not valid YAML"),
        "{:?}",
        report.notes
    );
    assert_eq!(lines(&ask(&repository, "a.yml", "b")), ["Alice added b: 1"]);

    repository.commit("Dave", "broken again", &[("a.yml", "a: [2\nb: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Carol changed a: 1 -> 2", "Alice added a: 1"]);
    let mut line = request(&repository, "a.yml:1", "");
    line.path = None;
    let problem = history(&line).unwrap_err();
    assert!(problem.message.contains("line 1 is not known"), "{problem}");
}

#[test]
fn a_file_that_never_was_yaml_is_an_error() {
    let repository = Repository::new("never");
    repository.commit("Alice", "first", &[("a.yml", "a: [1\n")]);
    let problem = history(&request(&repository, "a.yml", "a")).unwrap_err();
    assert!(problem.message.contains("none of the"), "{problem}");
}

#[test]
fn authors_and_dates_are_those_of_git() {
    let repository = Repository::new("mailmap");
    repository.commit("ally", "first", &[("sub/a.yml", "a: 1\n")]);
    repository.commit(
        "Bob",
        "map",
        &[(".mailmap", "Alice Example <alice@example.org> <ally@example.org>\n")],
    );
    let report = ask(&repository, "sub/a.yml", "a");
    let commit = report.changes[0].commit.as_ref().unwrap();
    let expected = repository.git(&["log", "--format=%H|%aN|%aE|%aI|%s", "--", "sub/a.yml"]);
    let [author, email, date] = [&commit.author, &commit.email, &commit.date].map(|text| text.as_deref().unwrap());
    let found = [commit.id.as_str(), author, email, date, &commit.subject];
    assert_eq!(found.join("|"), expected.trim());
    assert_eq!((author, email), ("Alice Example", "alice@example.org"));
}

#[test]
fn names_are_read_whatever_encoding_the_repository_wants() {
    let repository = Repository::new("encoding");
    repository.git(&["config", "i18n.logOutputEncoding", "ISO-8859-1"]);
    repository.commit("Jörg", "größer", &[("a.yml", "a: 1\n")]);
    let report = ask(&repository, "a.yml", "a");
    let commit = report.changes[0].commit.as_ref().unwrap();
    assert_eq!(
        (commit.author.as_deref(), commit.subject.as_str()),
        (Some("Jörg"), "größer")
    );
}

#[test]
fn file_names_are_taken_as_they_are() {
    let repository = Repository::new("names");
    let names = [
        "with space.yml",
        "ümläut.yml",
        "[a]*.yml",
        "-dash.yml",
        "a:3.yml",
        ":(glob)x.yml",
        "quote\"'.yml",
    ];
    // Windows has no names with these signs
    let is_possible = |name: &&str| !(cfg!(windows) && name.contains(['*', ':', '"']));
    let names: Vec<&str> = names.into_iter().filter(is_possible).collect();
    assert!(names.len() > 2);
    let files: Vec<_> = names.iter().map(|name| (*name, "a: 1\n")).collect();
    repository.commit("Alice", "first", &files);
    for name in names {
        expect(&repository, name, "a", &["Alice added a: 1"]);
    }
}

#[test]
fn every_kind_of_repository_is_read() {
    let repository = Repository::with("sha256", &["--object-format=sha256"]);
    repository.commit("Alice", "first", &[("a/b/c.yml", COMPOSE)]);
    repository.delete("a/b/c.yml");
    repository.commit("Bob", "move", &[("d.yml", COMPOSE)]);
    expect(
        &repository,
        "d.yml",
        "services.db.user",
        &[
            "Bob renamed  from a/b/c.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
    // a second folder with the same repository
    let second = repository.beside("sha256-second");
    repository.git(&["worktree", "add", "-q", &second, "-b", "second"]);
    let asked = Request {
        file: format!("{second}/d.yml"),
        path: Some("services.db.user".into()),
        ..Request::default()
    };
    assert_eq!(history(&asked).unwrap().changes.len(), 2);
    // a repository without files on the disk
    let bare = repository.clone("bare.git", &["--bare"]);
    expect(
        &bare,
        "d.yml",
        "services.db.user",
        &[
            "Bob renamed  from a/b/c.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
}

#[test]
fn a_wrong_clock_does_not_mix_up_the_order() {
    let repository = Repository::new("clock");
    for (number, day) in [5, 9, 1, 30, 2, 2].iter().enumerate() {
        repository.set_day(*day);
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\n"))]);
    }
    let report = ask(&repository, "a.yml", "a");
    let expected: Vec<_> = (1..6)
        .rev()
        .map(|number| format!("Alice changed a: {} -> {number}", number - 1))
        .collect();
    assert_eq!(lines(&report)[..5], expected);
    assert_eq!(report.changes.len(), 6);
}

/// The first commit has a later date than everything after it.
#[test]
fn a_wrong_clock_before_a_merge() {
    let repository = Repository::new("clock-merge");
    repository.set_day(30);
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.set_day(2);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 1\nb: 2\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 2\nb: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "",
        &[
            "Carol changed b: 1 -> 2",
            "Bob changed a: 1 -> 2",
            "Alice added : 2 values",
        ],
    );
}

/// Everything that a repository can name a program for. Each trap is first shown to work with the usual git.
#[cfg(unix)]
#[test]
fn a_hostile_repository_runs_nothing() {
    let repository = Repository::new("hostile");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n"), ("x.yml", "b: 1\n")]);
    repository.commit(
        "Bob",
        "second",
        &[("a.yml", "a: 2\n"), (".gitattributes", "*.yml diff=trap filter=trap\n")],
    );
    let marker = repository.outside("hostile-marker/ran", "");
    let has_run = || std::fs::read_to_string(&marker).is_ok_and(|text| !text.is_empty());
    let forget = || std::fs::write(&marker, "").unwrap();
    let trap = repository.trap(".git/trap", &marker);
    let shell = format!("sh {trap}");
    for (key, value) in [
        ("core.fsmonitor", trap.as_str()),
        ("core.pager", &shell),
        ("core.editor", &shell),
        ("core.sshCommand", &shell),
        ("core.hooksPath", &repository.path(".git/traps")),
        ("diff.external", &trap),
        ("diff.trap.textconv", &shell),
        ("diff.trap.command", &trap),
        ("filter.trap.smudge", &shell),
        ("filter.trap.clean", &shell),
        ("filter.trap.process", &shell),
        ("gpg.program", &trap),
        ("log.showSignature", "true"),
        ("alias.rev-list", &format!("!{trap}")),
        ("alias.cat-file", &format!("!{trap}")),
        ("credential.helper", &format!("!{shell}")),
        ("protocol.allow", "always"),
        ("protocol.ext.allow", "always"),
        ("remote.origin.url", &format!("ext::{shell}")),
        ("remote.origin.uploadpack", &shell),
        ("remote.origin.promisor", "true"),
        ("remote.origin.partialclonefilter", "blob:none"),
        ("extensions.partialClone", "origin"),
        ("core.repositoryformatversion", "1"),
    ] {
        repository.git(&["config", key, value]);
    }
    for hook in [
        "post-index-change",
        "reference-transaction",
        "pre-auto-gc",
        "post-checkout",
        "fsmonitor-watchman",
    ] {
        repository.trap(&format!(".git/traps/{hook}"), &marker);
        repository.trap(&format!(".git/hooks/{hook}"), &marker);
    }
    // programs called git in the folders of the repository
    repository.trap("git", &marker);
    repository.trap("bin/git", &marker);
    repository.loose_objects();
    for command in [&["status"][..], &["log", "-p"], &["fetch"]] {
        forget();
        repository.try_git(command);
        assert!(has_run(), "the trap does not work with git {command:?}");
    }
    // an old version is missing, so git would get it from the remote
    let missing = repository.git(&["rev-parse", "HEAD~1:a.yml"]);
    repository.remove_object(missing.trim());
    forget();
    repository.try_git(&["cat-file", "-p", missing.trim()]);
    assert!(has_run(), "git does not ask the remote");
    forget();
    let before = repository.list_files();
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["Bob present a: 2"]);
    assert!(!has_run(), "the library ran something");
    assert_eq!(lines(&ask(&repository, "x.yml", "b")), ["Alice added b: 1"]);
    let path = format!(".:bin::{}", std::env::var("PATH").unwrap());
    for arguments in [
        &["a.yml"][..],
        &["a.yml", "a", "-p"],
        &["x.yml", "b", "--comments"],
        &["a.yml", "a", "--since", "2020-01-01"],
    ] {
        let output = log_program()
            .args(arguments)
            .current_dir(repository.path(""))
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(!has_run(), "{arguments:?} ran something");
    }
    assert_eq!(repository.list_files(), before, "the repository was changed");
}

/// A commit can remove thousands of files, and one start of git for each of them took minutes.
#[cfg(unix)]
#[test]
fn git_is_not_started_for_every_removed_file() {
    use std::os::unix::fs::PermissionsExt;
    let repository = Repository::new("many removed files");
    let text = |number: usize| format!("a: 1\nb: {number}\nc: {{d: 1, e: {number}}}\n");
    let names: Vec<String> = (0..500)
        .map(|number| format!("d{}/f{number}.yml", number % 7))
        .collect();
    for (number, name) in names.iter().enumerate() {
        repository.write(name, &text(number));
    }
    repository.commit("Alice", "many files", &[]);
    for name in &names {
        std::fs::remove_file(repository.path(name)).unwrap();
    }
    repository.commit("Bob", "only one is left", &[("f.yml", &text(33))]);
    repository.commit(
        "Carol",
        "another value",
        &[("f.yml", &text(8).replace("e: 8", "e: 33"))],
    );
    let tools = repository.beside("many removed files tools");
    std::fs::create_dir_all(&tools).unwrap();
    let path = std::env::var("PATH").unwrap();
    let script = format!("#!/bin/sh\necho x >> '{tools}/count'\nPATH='{path}'\nexec git \"$@\"\n");
    std::fs::write(format!("{tools}/git"), script).unwrap();
    std::fs::set_permissions(format!("{tools}/git"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = log_program()
        .args(["f.yml", "b"])
        .current_dir(repository.path(""))
        .env("PATH", format!("{tools}:{path}"))
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("33 -> 8") && said.contains("d5/f33.yml"), "{said}");
    let count = std::fs::read_to_string(format!("{tools}/count"))
        .unwrap()
        .lines()
        .count();
    assert!(count < 40, "git was started {count} times");
}

/// Devices and pipes in the place of a file would keep the program waiting.
#[cfg(unix)]
#[test]
fn links_are_followed_only_to_usual_files() {
    let repository = Repository::new("links");
    repository.commit("Alice", "first", &[("real/a.yml", "a: 1\n")]);
    std::os::unix::fs::symlink("real/a.yml", repository.path("link.yml")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", repository.path("zero.yml")).unwrap();
    expect(&repository, "link.yml", "a", &["Alice added a: 1"]);
    let problem = history(&request(&repository, "zero.yml", "a")).unwrap_err();
    assert!(!problem.message.is_empty());
}

/// The contents under an older name are not in this copy, so nobody can say that the value is new.
#[cfg(unix)]
#[test]
fn missing_contents_under_an_older_name_are_said() {
    let repository = Repository::new("missing-older-name");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    repository.delete("old.yml");
    let newer = COMPOSE.replace("1.27", "1.28");
    repository.commit("Bob", "other name", &[("new.yml", &newer)]);
    let expected = [
        "Bob renamed  from old.yml (5 of 6)",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "new.yml", "services.web.restart", &expected);
    repository.loose_objects();
    let id = repository.git(&["rev-parse", "HEAD~1:old.yml"]);
    repository.remove_object(id.trim());
    let report = ask(&repository, "new.yml", "services.web.restart");
    assert_eq!(lines(&report), ["Bob added services.web.restart: always"]);
    let note = "1 older version is not in this copy of the repository, so the history ends there: use a full copy";
    assert_eq!(report.notes, [note]);
}

/// Older versions that cannot change the answer are not read.
#[cfg(unix)]
#[test]
fn the_search_ends_with_the_answer() {
    let repository = Repository::new("early-end");
    for number in 0..5 {
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\nb: 1\n"))]);
    }
    let old = repository.git(&["rev-parse", "HEAD~3:a.yml"]);
    repository.loose_objects();
    repository.remove_object(old.trim());
    let ask = |path: Option<&str>, most: Option<usize>, since: Option<&str>| {
        let asked = Request {
            most,
            since: since.map(str::to_string),
            ..request_for(&repository, "a.yml", path)
        };
        let report = history(&asked).unwrap();
        (report.changes.len(), report.notes.len())
    };
    assert_eq!(ask(Some("a"), None, None), (3, 1), "the missing content is noticed");
    assert_eq!(ask(Some("a"), Some(1), None), (1, 0));
    assert_eq!(ask(Some("a"), None, Some("2026-01-06")), (1, 0));
    assert_eq!(ask(None, Some(1), None), (1, 0));
    assert_eq!(ask(None, None, Some("2026-01-06")), (1, 0));
    // whether something new was there before is only known at the end
    repository.commit("Bob", "new", &[("a.yml", "a: 4\nb: 1\nc: 1\n")]);
    assert_eq!(ask(Some("c"), Some(1), None), (1, 1));
}

#[test]
fn a_broken_version_is_noted_only_on_the_way_of_the_value() {
    let repository = Repository::new("broken-on-a-branch");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "two", &[("a.yml", &text("1", "2"))]);
    repository.commit("Carol", "broken", &[("a.yml", "one: 1\ntwo: [\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "main", &[("a.yml", &text("2", "1"))]);
    repository.merge("Erin", "merge", "side", &[("a.yml", &text("2", "2"))]);
    for path in ["one", "last"] {
        let report = ask(&repository, "a.yml", path);
        assert_eq!((report.notes.len(), report.skipped.len()), (0, 0), "{path}");
    }
    let report = ask(&repository, "a.yml", "two");
    assert_eq!(lines(&report), ["Bob changed two: 1 -> 2", "Alice added two: 1"]);
    assert_eq!((report.notes.len(), report.skipped.len()), (1, 1));
}
