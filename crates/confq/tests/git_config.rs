//! The files of git, such as `.gitconfig`, with `git config` as the witness.

#[cfg(test)]
mod workplace;

use std::process::Command;
use workplace::Workplace;

const CONFIG: &str = "\
# mine
[user]
\tname = Ada
[Core]
\teditor = \"code --wait\" ; the usual one
\tbare
[remote \"origin\"]
\turl = https://ada:hunter1@git.example/shop.git
\tfetch = +refs/heads/*:refs/remotes/origin/*
\tfetch = +refs/pull/*:refs/x/*
[branch \"feature/x.y\"]
\tremote = origin
[url \"git@git.example:\"]
\tinsteadOf = https://git.example/
[remote \"origin\"]
\tprune = true
[alias]
\tlg = \"log ; true\" --graph \\
    --all
";
const MODULES: &str = "\
[submodule \"lib/a\"]
\tpath = lib/a
\turl = https://git.example/a.git
[submodule \"lib/b\"]
\tpath = lib/b
\turl = https://git.example/b.git
";

#[cfg(test)]
fn place() -> Workplace {
    Workplace::new(&[(".gitconfig", CONFIG), (".gitmodules", MODULES)])
}

/// Every key and value as git reads them, in the order of the file.
#[cfg(test)]
fn as_git(place: &Workplace, file: &str) -> Vec<String> {
    let mut command = Command::new("git");
    command.args(["config", "--list", "-z", "--file"]).arg(place.path(file));
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", place.read(file));
    let list = String::from_utf8(output.stdout).unwrap();
    list.split_terminator('\0').map(str::to_string).collect()
}

#[test]
fn a_path_is_the_name_that_git_uses() {
    let place = place();
    for (arguments, expected) in [
        (vec!["get", ".gitconfig", "user.name"], "Ada\n"),
        (vec!["get", ".gitconfig", "core.editor"], "code --wait\n"),
        (vec!["get", ".gitconfig", "CORE.Editor"], "code --wait\n"),
        (vec!["get", ".gitconfig", "remote.origin.prune"], "true\n"),
        (
            vec!["get", ".gitconfig", "remote.origin.fetch[1]"],
            "+refs/pull/*:refs/x/*\n",
        ),
        (vec!["get", ".gitconfig", "branch.feature/x.y.remote"], "origin\n"),
        (
            vec!["get", ".gitconfig", "url.git@git.example:.insteadof"],
            "https://git.example/\n",
        ),
        (vec!["get", ".gitconfig", "alias.lg"], "log ; true --graph     --all\n"),
        (vec!["get", ".gitconfig:12"], "origin\n"),
        (vec!["get", ".gitmodules", "submodule[*].path"], "lib/a\nlib/b\n"),
        (
            vec!["get", ".gitmodules", "submodule.lib/b"],
            "\tpath = lib/b\n\turl = https://git.example/b.git\n",
        ),
        (vec!["get", ".gitmodules", "submodule"], MODULES),
        (
            vec!["paths", ".gitmodules", "submodule.lib/a"],
            "submodule.lib/a.path\tlib/a\nsubmodule.lib/a.url\thttps://git.example/a.git\n",
        ),
    ] {
        assert_eq!(place.run(&arguments).says(0, &[]).output, expected, "{arguments:?}");
    }
    place
        .run(&["get", ".gitconfig", "core.bare"])
        .says(0, &["git reads a name without = as true"]);
    place
        .run(&["lint", ".gitconfig", ".gitmodules"])
        .says(0, &["no findings"]);
}

/// The line that changes, and nothing else for git.
#[test]
fn git_reads_exactly_the_change() {
    let place = place();
    for (arguments, old, new, git_old, git_new) in [
        (
            vec!["set", "user.name", "Ada L"],
            "Ada\n",
            "Ada L\n",
            "user.name\nAda",
            "user.name\nAda L",
        ),
        (
            vec!["set", "user.name", " a # \"b\"\n"],
            "Ada\n",
            "\" a # \\\"b\\\"\\n\"\n",
            "user.name\nAda",
            "user.name\n a # \"b\"\n",
        ),
        (
            vec!["set", "core.editor", "vi"],
            "code --wait",
            "vi",
            "code --wait",
            "vi",
        ),
        (
            vec!["set", "core.bare", "false"],
            "bare\n",
            "bare = false\n",
            "core.bare",
            "core.bare\nfalse",
        ),
        (
            vec!["set", "alias.lg", "log"],
            "\"log ; true\" --graph \\\n    --all",
            "log",
            "log ; true --graph     --all",
            "log",
        ),
        (
            vec!["set", "remote.origin.fetch[1]", "x"],
            "+refs/pull/*:refs/x/*",
            "x",
            "+refs/pull/*:refs/x/*",
            "x",
        ),
        (
            vec!["rename", "user.name", "email"],
            "name = Ada",
            "email = Ada",
            "user.name",
            "user.email",
        ),
        (
            vec!["rename", "branch.feature/x.y", "a\"b"],
            "feature/x.y",
            "a\\\"b",
            "feature/x.y",
            "a\"b",
        ),
    ] {
        place.write(".gitconfig", CONFIG);
        let before = as_git(&place, ".gitconfig").join("\0");
        let words = [&[arguments[0], ".gitconfig"], &arguments[1..]].concat();
        place.run(&words).says(0, &[]);
        assert_eq!(place.read(".gitconfig"), CONFIG.replacen(old, new, 1), "{arguments:?}");
        assert_eq!(
            as_git(&place, ".gitconfig").join("\0"),
            before.replacen(git_old, git_new, 1),
            "{arguments:?}"
        );
    }
    for (arguments, count, wanted) in [
        (
            vec!["set", ".gitconfig", "user.email", "a@b.example"],
            1,
            "user.email\na@b.example",
        ),
        (
            vec!["set", ".gitconfig", "remote.origin.fetch[+]", "x"],
            1,
            "remote.origin.fetch\nx",
        ),
        (vec!["set", ".gitconfig", "user.name[+]", "x"], 1, "user.name\nx"),
        (
            vec!["set", ".gitconfig", "pull.rebase", "true", "--create"],
            1,
            "pull.rebase\ntrue",
        ),
        (
            vec!["set", ".gitconfig", "a.b \"c.d.e", "1", "--create"],
            1,
            "a.b \"c.d.e\n1",
        ),
        (
            vec!["delete", ".gitconfig", "remote.origin.fetch"],
            -2,
            "user.name\nAda",
        ),
        (vec!["delete", ".gitconfig", "remote.origin"], -4, "user.name\nAda"),
        (vec!["delete", ".gitconfig", "alias.lg"], -1, "user.name\nAda"),
    ] {
        place.write(".gitconfig", CONFIG);
        let before = as_git(&place, ".gitconfig").len();
        place.run(&arguments).says(0, &[]);
        let after = as_git(&place, ".gitconfig");
        assert_eq!(after.len(), before.checked_add_signed(count).unwrap(), "{arguments:?}");
        assert!(after.iter().any(|entry| entry == wanted), "{arguments:?} {after:?}");
    }
}

#[test]
fn a_new_name_of_a_section_is_noted_where_the_old_one_is_used() {
    let place = place();
    place
        .run(&["rename", ".gitconfig", "remote.origin", "up"])
        .says(0, &["lines 9, 12", "still has the old name"]);
    let expected = CONFIG.replace("[remote \"origin\"]", "[remote \"up\"]");
    assert_eq!(place.read(".gitconfig"), expected);
}

#[test]
fn what_git_cannot_read_is_refused() {
    let place = place();
    for (arguments, words) in [
        (vec!["set", ".gitconfig", "email", "x"], "git needs one"),
        (
            vec!["set", ".gitconfig", "user.e_mail", "x"],
            "no name that git can read",
        ),
        (
            vec!["set", ".gitconfig", "user.name", "a\u{7}"],
            "has a character that no value can have",
        ),
        (
            vec!["set", ".gitconfig", "remote.origin.fetch", "x"],
            "remote.origin.fetch[0] is the first one",
        ),
        (
            vec!["rename", ".gitconfig", "user", "a b"],
            "this is no name for a section",
        ),
        (
            vec!["rename", ".gitconfig", "user", "core"],
            "core is there already, on line 4",
        ),
        (vec!["sort", ".gitconfig", "user"], "this is a config file of git"),
    ] {
        place.run(&arguments).says(2, &[words]);
        assert_eq!(place.read(".gitconfig"), CONFIG, "{arguments:?}");
    }
    place.write(".gitconfig", "[a]\n\tb c = hunter1\n");
    let run = place.run(&["get", ".gitconfig", "a.b"]);
    run.says(2, &["git cannot read this line"]);
    assert!(!run.messages.contains("hunter"));
}

/// A url can have a token in it. `.gitmodules` is for everybody.
#[test]
fn only_get_shows_a_value_of_gitconfig() {
    let place = place();
    let old = CONFIG.replace("hunter1", "hunter2");
    place.write("old/.gitconfig", &old);
    for words in [
        vec!["paths", ".gitconfig"],
        vec![".gitconfig"],
        vec!["diff", "old/.gitconfig", ".gitconfig"],
        vec!["delete", ".gitconfig", "remote.origin.url", "--dry-run"],
        vec!["set", ".gitconfig", "remote.origin.url", "hunter3", "--dry-run"],
        vec!["set", ".gitconfig", "remote.origin", "hunter3"],
    ] {
        let run = place.run(&words);
        assert!(
            !format!("{}{}", run.output, run.messages).contains("hunter"),
            "{words:?}\n{}{}",
            run.output,
            run.messages
        );
    }
}

#[test]
fn a_note_about_a_renamed_remote_looks_only_at_keys_that_name_one() {
    let text = "[remote \"up\"]\n\turl = https://git.example/up/shop\n[branch \"main\"]\n\tremote = up\n\tdescription = up\n\
                [sendemail]\n\tsmtpPass = up\n";
    let place = Workplace::new(&[(".gitconfig", text)]);
    let run = place.run(&["rename", ".gitconfig", "remote.up", "new"]);
    run.says(
        0,
        &["line 4: remote.up is new now, but this value still has the old name"],
    );
    assert!(!run.messages.contains("lines"), "{}", run.messages);
}
