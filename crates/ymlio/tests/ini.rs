//! The commands that also know INI files.

#[cfg(test)]
mod workplace;

use std::process::Command;
use workplace::Workplace;

const APP: &str = "\
; the app
[server]
port = 80 ; public
host=\"a b\"

; where things are
[s.t]
log.level : info
paths =
  one
  two
url = http://%(port)s/%(x)s
x = 1

[old]
a = 1
; b = 2

[last]
flag
";
const SETUP: &str = "\
[metadata]
name = shop

[options]
requires =
    a>=1
    # why
    b
packages = find:

[tool:pytest]
opts = \"-q\"
";
const NPMRC: &str = "//registry.npmjs.org/:_authToken=hunter1\nsave-exact=true\n";
const PYPIRC: &str = "[pypi]\nusername = __token__\npassword = hunter2\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("app.ini", APP),
        ("setup.cfg", SETUP),
        (".npmrc", NPMRC),
        (".pypirc", PYPIRC),
        ("php.ini", "[PHP]\nengine = On\n"),
        ("etc/a.conf", "[s]\nport = 1\n"),
        ("etc/b.conf", "[s]\nport = 2\n"),
        ("nginx.conf", "events {\n  a 1;\n}\n"),
        ("broken.conf", "[s]\na = 1\nwhat is this\n"),
        ("yaml.conf", "s:\n  port: 1\n"),
        ("twice.ini", "[s]\na = 1\n[t]\n[s]\nb = 1\na = 2\nc[] = 1\nc[] = 2\n"),
        ("tox.ini", "[tox]\nA = 1\na = 2\n[t]\n[tox]\n"),
    ])
}

#[test]
fn values_are_found_by_section_and_key() {
    let place = place();
    for (arguments, expected) in [
        (
            vec!["paths", "app.ini"],
            "server.port\t80\nserver.host\ta b\n\"s.t\".\"log.level\"\tinfo\n\"s.t\".paths\t\\none\\ntwo\n\
             \"s.t\".url\thttp://%(port)s/%(x)s\n\"s.t\".x\t1\nold.a\t1\nlast.flag\t\n",
        ),
        (vec!["get", "app.ini", "server.host"], "a b\n"),
        (vec!["get", "app.ini", "s.t.log.level"], "info\n"),
        (vec!["get", "app.ini", "\"s.t\".x"], "1\n"),
        (vec!["get", "app.ini:4"], "a b\n"),
        (vec!["get", "app.ini", "server"], "port = 80 ; public\nhost=\"a b\"\n"),
        (vec!["get", "app.ini", "[*].a"], "1\n"),
        (vec!["get", "setup.cfg", "options.requires"], "\na>=1\nb\n"),
        (vec!["get", "setup.cfg", "tool:pytest.opts"], "\"-q\"\n"),
        (vec!["get", "etc/*.conf", "s.port"], "1\n2\n"),
        (vec!["get", ".npmrc", "//registry.npmjs.org/:_authToken"], "hunter1\n"),
        (vec!["get", ".pypirc", "pypi.password"], "hunter2\n"),
        (vec!["get", "yaml.conf", "s.port"], "1\n"),
    ] {
        assert_eq!(place.run(&arguments).says(0, &[]).output, expected, "{arguments:?}");
    }
    let run = place.run(&["get", "app.ini", "last", "--format", "json"]);
    assert!(run.output.contains("\"data\": {\"flag\": null}"), "{}", run.output);
}

#[test]
fn only_what_is_named_changes() {
    for (name, arguments, old, new) in [
        (
            "app.ini",
            vec!["set", "app.ini", "server.port", "81"],
            "port = 80",
            "port = 81",
        ),
        (
            "app.ini",
            vec!["set", "app.ini", "s.t.log.level", "warn"],
            ": info",
            ": warn",
        ),
        (
            "app.ini",
            vec!["set", "app.ini", "server.user", "joe"],
            "a b\"\n",
            "a b\"\nuser=joe\n",
        ),
        (
            "app.ini",
            vec!["set", "app.ini", "new.a", "1", "--create"],
            "flag\n",
            "flag\n\n[new]\na = 1\n",
        ),
        (
            "app.ini",
            vec!["delete", "app.ini", "server.host"],
            "host=\"a b\"\n",
            "",
        ),
        (
            "app.ini",
            vec!["delete", "app.ini", "old"],
            "[old]\na = 1\n; b = 2\n\n",
            "",
        ),
        ("app.ini", vec!["delete", "app.ini", "last"], "\n[last]\nflag\n", ""),
        (
            "app.ini",
            vec!["rename", "app.ini", "server.port", "listen"],
            "port = 80",
            "listen = 80",
        ),
        ("app.ini", vec!["rename", "app.ini", "s.t", "web"], "[s.t]", "[web]"),
        ("app.ini", vec!["rename", "app.ini:2", "web"], "[server]", "[web]"),
        (
            "setup.cfg",
            vec!["set", "setup.cfg", "options.requires", "c"],
            "=\n    a>=1\n    # why\n    b\n",
            "= c\n",
        ),
        (
            "setup.cfg",
            vec!["delete", "setup.cfg", "options.requires"],
            "requires =\n    a>=1\n    # why\n    b\n",
            "",
        ),
        (
            "setup.cfg",
            vec!["set", "setup.cfg", "metadata.name", "a#\"b\""],
            "shop",
            "a#\"b\"",
        ),
        (
            ".npmrc",
            vec!["set", ".npmrc", "//x.example/:_authToken", "1"],
            "true\n",
            "true\n//x.example/:_authToken=1\n",
        ),
        ("etc/b.conf", vec!["set", "etc/*.conf", "s.port", "1"], "2", "1"),
    ] {
        let place = place();
        let before = place.read(name);
        assert!(before.contains(old), "{arguments:?}");
        place.run(&arguments).says(0, &[]);
        assert_eq!(place.read(name), before.replacen(old, new, 1), "{arguments:?}");
    }
}

#[test]
fn a_note_names_the_values_of_the_same_section_that_use_a_key() {
    let place = place();
    let run = place.run(&["rename", "app.ini", "s.t.x", "y"]);
    run.says(0, &["line 12", "still uses the old name"]);
    let run = place.run(&["rename", "app.ini", "server.port", "listen"]);
    assert!(!run.messages.contains("old name"), "{}", run.messages);
}

#[test]
fn a_key_and_a_section_can_have_the_same_name() {
    const BOTH: &str = "home = Start\n\n[home]\ntitle = Hi\n\n[other]\na = 1\n";
    let place = Workplace::new(&[("a.ini", BOTH)]);
    assert_eq!(place.run(&["get", "a.ini", "home.title"]).says(0, &[]).output, "Hi\n");
    place
        .run(&["get", "a.ini", "home"])
        .says(2, &["home is a key on line 1 and a section on line 3"]);
    place
        .run(&["delete", "a.ini", "home"])
        .says(2, &["ymlio delete a.ini:1 takes the one on line 1"]);
    place
        .run(&["rename", "a.ini", "home", "b"])
        .says(2, &["ymlio rename a.ini:1 b takes the one on line 1"]);
    place.run(&["lint", "a.ini"]).says(0, &["no findings"]);
    for (arguments, new) in [
        (vec!["set", "a.ini", "home", "x"], BOTH.replace("Start", "x")),
        (vec!["set", "a.ini", "home.title", "x"], BOTH.replace("Hi", "x")),
        (vec!["delete", "a.ini", "home.title"], BOTH.replace("title = Hi\n", "")),
        (vec!["delete", "a.ini:1"], BOTH.replace("home = Start\n\n", "")),
        (vec!["delete", "a.ini:3"], BOTH.replace("[home]\ntitle = Hi\n\n", "")),
        (vec!["rename", "a.ini:1", "b"], BOTH.replace("home =", "b =")),
        (vec!["rename", "a.ini:3", "b"], BOTH.replace("[home]", "[b]")),
    ] {
        place.write("a.ini", BOTH);
        place.run(&arguments).says(0, &[]);
        assert_eq!(place.read("a.ini"), new, "{arguments:?}");
    }
}

/// The big distributions ship `my.cnf` like this.
#[test]
fn an_include_of_mysql_stays_where_it_is() {
    const MARIADB: &str = "[client-server]\nsocket = /run/mysqld.sock\n\n# more files\n!includedir /etc/mysql/conf.d/\n\
                           !includedir /etc/mysql/mariadb.conf.d/\n";
    const MYSQL: &str = "#\n# settings\n#\n\n!includedir /etc/mysql/conf.d/\n";
    const REDHAT: &str = "#\n# for all\n#\n[client-server]\n\n#\n# more files\n#\n!includedir /etc/my.cnf.d\n\n";
    let place = Workplace::new(&[("my.cnf", "")]);
    for (before, arguments, after) in [
        (
            MARIADB,
            vec!["set", "my.cnf", "client-server.port", "3307"],
            MARIADB.replace("sock\n", "sock\nport = 3307\n"),
        ),
        (
            MARIADB,
            vec!["set", "my.cnf", "client-server.socket", "/x"],
            MARIADB.replace("/run/mysqld.sock", "/x"),
        ),
        (
            MARIADB,
            vec!["delete", "my.cnf", "client-server.socket"],
            MARIADB.replace("socket = /run/mysqld.sock\n", ""),
        ),
        (
            MARIADB,
            vec!["delete", "my.cnf", "client-server"],
            "# more files".to_string() + MARIADB.split_once("# more files").unwrap().1,
        ),
        (
            MYSQL,
            vec!["set", "my.cnf", "mysqld.port", "3307", "--create"],
            format!("{MYSQL}\n[mysqld]\nport = 3307\n"),
        ),
        (
            REDHAT,
            vec!["set", "my.cnf", "client-server.port", "3307"],
            REDHAT.replace("server]\n", "server]\nport = 3307\n"),
        ),
        (
            REDHAT,
            vec!["delete", "my.cnf", "client-server"],
            REDHAT.replace("[client-server]\n\n", "\n"),
        ),
    ] {
        place.write("my.cnf", before);
        place.run(&arguments).says(0, &[]);
        assert_eq!(place.read("my.cnf"), after, "{arguments:?}");
    }
    place.write("my.cnf", "[a]\nx = 1\n!include b.cnf\ny = 2\n");
    place
        .run(&["delete", "my.cnf", "a"])
        .says(2, &["has an !include between its keys", "line 3"]);
    assert_eq!(place.run(&["get", "my.cnf", "a.y"]).says(0, &[]).output, "2\n");
    place.run(&["lint", "my.cnf"]).says(0, &["no findings"]);
}

#[test]
fn what_programs_read_differently_stays_as_it_is() {
    let place = place();
    for (arguments, words) in [
        (vec!["set", "app.ini", "s.t.paths", "x"], "more than one line"),
        (vec!["delete", "app.ini", "s.t.paths"], "do not agree where it ends"),
        (vec!["set", "app.ini", "server.port", "a;b"], "do not agree"),
        (vec!["set", "app.ini", "server.prt", "1"], "typo of port"),
        (
            vec!["set", "app.ini", "server.PORT", "1", "--create"],
            "upper and lower case",
        ),
        (vec!["set", "app.ini", "servr.port", "1"], "--create adds all of it"),
        (vec!["set", "app.ini", "server", "1"], "name a key in it"),
        (vec!["set", "app.ini", "last.flag", "1"], "the line has no ="),
        (
            vec!["set", "app.ini", "server.port", "1", "--yaml"],
            "an INI file is a text",
        ),
        (vec!["set", "setup.cfg", "metadata.name", "a #b"], "do not agree"),
        (
            vec!["rename", "app.ini", "server.port", "HOST"],
            "host is there already, on line 4",
        ),
        (
            vec!["rename", "app.ini", "server", "old"],
            "old is there already, on line 15",
        ),
        (vec!["set", "twice.ini", "s.a", "1"], "line 2 and on line 6"),
        (
            vec!["set", "setup.cfg", "options.requires", "a\nb"],
            "has more than one line",
        ),
        (vec!["set", "twice.ini", "s.\"c[]\"", "1"], "names with [] are a list"),
        (vec!["get", "twice.ini", "s.\"c[]\""], "because [] makes a list"),
        (
            vec!["delete", "twice.ini", "s.\"c[]\""],
            "ymlio delete twice.ini:8 takes the one on line 8",
        ),
        (vec!["sort", "app.ini", "server"], "this is an INI file"),
    ] {
        let before = place.read(arguments[1]);
        place.run(&arguments).says(2, &[words]);
        assert_eq!(place.read(arguments[1]), before, "{arguments:?}");
    }
}

#[test]
fn a_file_that_is_no_ini_is_explained_in_one_sentence() {
    let place = place();
    for (arguments, words) in [
        (
            vec!["get", "nginx.conf", "a.b"],
            "nginx.conf: this is neither YAML nor INI, because it has no line such as [section]",
        ),
        (
            vec!["get", "broken.conf", "s.a"],
            "broken.conf: this is neither YAML nor INI, because line 3 is no key = value",
        ),
        (
            vec!["get", "php.ini", "PHP.engine"],
            "php.ini: this file has rules of its own, and ymlio does not know them",
        ),
    ] {
        place.run(&arguments).says(2, &[words]);
    }
    place
        .run(&["paths", "*.ini"])
        .says(0, &["php.ini: this file has rules of its own", "so it is left out"]);
}

#[test]
fn lint_finds_what_is_there_twice() {
    let place = place();
    place
        .run(&["lint", "app.ini", "setup.cfg", ".npmrc", ".pypirc"])
        .says(0, &["no findings in 4 files"]);
    let run = place.run(&["lint", "twice.ini", "tox.ini"]);
    let lines: Vec<&str> = run.output.lines().collect();
    assert_eq!(run.code, 1);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("tox.ini:3:1: a is there already on line 2, and the tools of Python refuse"));
    assert!(lines[1].starts_with("tox.ini:5:2: The section tox is there already on line 1"));
    assert!(lines[2].starts_with("twice.ini:6:1: a is there already on line 2, and some programs take the last one"));
}

#[test]
fn diff_and_log_know_the_values() {
    let place = place();
    place.write(
        "new.ini",
        &APP.replace("= 80", "= 81").replace("[old]\na = 1", "[old]\nA = 1"),
    );
    let run = place.run(&["diff", "app.ini", "new.ini"]);
    assert_eq!(
        (run.code, run.output.as_str()),
        (1, "~ server.port: 80 -> 81\n- old.a: 1\n+ old.A: 1\n")
    );
    let git = |arguments: &[&str]| {
        let mut command = Command::new("git");
        command.current_dir(place.path("")).env("HOME", place.home());
        command.args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]);
        assert!(
            command
                .args(arguments)
                .output()
                .is_ok_and(|output| output.status.success())
        );
    };
    git(&["init", "-q"]);
    git(&["add", "-f", "app.ini", ".npmrc"]);
    git(&["commit", "-qm", "first"]);
    place.run(&["set", "app.ini", "server.port", "81"]).says(0, &[]);
    place
        .run(&["set", ".npmrc", "//registry.npmjs.org/:_authToken", "hunter3"])
        .says(0, &[]);
    git(&["commit", "-qam", "second"]);
    let run = place.run(&["log", "app.ini", "server.port"]);
    assert!(
        run.output.contains("changed  80 -> 81  second"),
        "{}{}",
        run.output,
        run.messages
    );
    let run = place.run(&["log", ".npmrc", "--patch"]);
    assert!(
        run.output.contains("_authToken") && !run.output.contains("hunter"),
        "{}",
        run.output
    );
}

/// Tokens stay unseen as in `.env`.
#[test]
fn no_token_is_shown_unless_get_asks_for_it() {
    let place = place();
    place.write("new/.npmrc", "//registry.npmjs.org/:_authToken=hunter4\n");
    for call in [
        "paths .npmrc",
        "paths .pypirc",
        "paths .pypirc pypi",
        "get .pypirc pypi.passwrd",
        "get .pypirc pypi.password.x",
        "set .pypirc pypi.password hunter5 --dry-run",
        "set .pypirc pypi.passwrd hunter5",
        "set .pypirc pip.password hunter5",
        "set .pypirc pypi hunter5",
        "set .pypirc pypi.password hunter5 --yaml",
        "set .pypirc pypi.password hunter5 --where pypi.password=hunter9",
        "set .npmrc //registry.npmjs.org/:_authToken hunter5;x",
        "set .npmrc //registry.npmjs.org/:_authTokn hunter5",
        "set .npmrc //registry.npmjs.org/:_authToken hunter5",
        "delete .npmrc //registry.npmjs.org/:_authToken --dry-run",
        "delete .pypirc pypi --dry-run",
        "rename .pypirc pypi.password token --dry-run",
        "lint .npmrc .pypirc",
        "diff .npmrc new/.npmrc",
        "sort .pypirc pypi",
        ".npmrc",
        ".pypirc",
    ] {
        let words: Vec<&str> = call.split(' ').collect();
        for format in [&[][..], &["--format", "json"]] {
            let run = place.run(&[&words[..], format].concat());
            let shown = format!("{}{}", run.output, run.messages);
            assert!(
                !shown.contains("hunter") && !shown.contains("panicked"),
                "{call} {format:?}\n{shown}"
            );
        }
    }
}
