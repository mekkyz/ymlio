//! `get` and `set` in `.env` and `.ini` files.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const ENV: &str =
    "# web\nexport PORT=80 # public\nSECRET=\"hunter2 x\"\nURL=http://a.b/#top\nMAIL=\nTWO=\"PORT=1\nx\"\n";
const INI: &str =
    "; app\n[server]\nport = 80 ; public\nhost=\"a b\"\n\n[s.t]\nlog.level : info\npaths =\n  one\n  two\n";

fn place() -> Workplace {
    Workplace::new(&[
        (".env", ENV),
        ("app.ini", INI),
        ("old.env", "PORT: 80\n"),
        ("windows.ini", "a=1\r\nb=2"),
        ("twice.env", "A=secret1\nA=secret2\n"),
        ("open.env", "A=\"secret1\nB=secret2\n"),
    ])
}

#[test]
fn values_are_read_by_section_and_key() {
    let place = place();
    for (arguments, expected) in [
        (["get", ".env", "PORT"], "80\n"),
        (["get", ".env", "SECRET"], "hunter2 x\n"),
        (["get", ".env", "TWO"], "PORT=1\nx\n"),
        (["get", "app.ini", "server.host"], "a b\n"),
        (["get", "app.ini", "s.t.log.level"], "info\n"),
        (["get", "app.ini", "s.t.paths"], "\none\ntwo\n"),
        (["get", "old.env", "PORT"], "80\n"),
    ] {
        place.run(&arguments).says(0, &[]);
        assert_eq!(place.run(&arguments).output, expected, "{arguments:?}");
    }
    place
        .run(&["get", ".env", "URL"])
        .says(0, &["line 4", "comment at this #"]);
}

#[test]
fn only_the_value_changes() {
    let place = place();
    let arguments = [
        "set", ".env", "PORT", "8080", "SECRET", "new x", "MAIL", "a b", "NEW", "1",
    ];
    place.run(&arguments).says(0, &["changed .env"]);
    let expected = ENV.replace("PORT=80", "PORT=8080").replace("hunter2 x", "new x");
    assert_eq!(place.read(".env"), expected.replace("MAIL=", "MAIL='a b'") + "NEW=1\n");
    let arguments = [
        "set",
        "app.ini",
        "server.port",
        "81",
        "server.user",
        "joe",
        "s.t.log.level",
        "warn",
    ];
    place.run(&arguments).says(0, &["line 3", "Python"]);
    let expected = INI.replace("80 ;", "81 ;").replace("\"a b\"\n", "\"a b\"\nuser=joe\n");
    assert_eq!(place.read("app.ini"), expected.replace("info", "warn"));
    place.run(&["set", "windows.ini", "c", "3"]).says(0, &[]);
    assert_eq!(place.read("windows.ini"), "a=1\r\nb=2\r\nc=3\r\n");
    place.run(&["set", "old.env", "PORT", "81"]).says(0, &[]);
    assert_eq!(place.read("old.env"), "PORT: 81\n");
}

#[test]
fn what_programs_read_differently_stays_as_it_is() {
    let place = place();
    for (arguments, words) in [
        (["set", ".env", "SECRET", "a'\"b"], "do not agree"),
        (["set", ".env", "PRT", "1"], "there is PORT beside it"),
        (["set", "app.ini", "server.port", "a;b"], "do not agree"),
        (["set", "app.ini", "s.t.paths", "x"], "more than one line"),
        (["set", "app.ini", "other.key", "x"], "--create"),
        (["set", "twice.env", "A", "x"], "on line 1 and on line 2"),
        (["set", "open.env", "B", "x"], "never closed"),
    ] {
        let before = place.read(arguments[1]);
        place.run(&arguments).says(2, &[words]);
        assert_eq!(place.read(arguments[1]), before, "{arguments:?}");
    }
}

#[test]
fn no_message_shows_a_value_of_an_env_file() {
    let place = place();
    for arguments in [
        vec!["set", ".env", "PORT", "8080", "--dry-run"],
        vec!["set", ".env", "SECRET", "hunter3"],
        vec!["set", ".env", "SECRET", "hunter4'\"$"],
        vec!["set", ".env", "SECRET", "hunter5", "--yaml"],
        vec!["set", "twice.env", "A", "hunter6"],
        vec!["set", "open.env", "B", "hunter7"],
        vec!["get", "open.env", "B"],
        vec!["get", ".env", "SECRT"],
    ] {
        let run = place.run(&arguments);
        for word in ["hunter", "secret", "8080", "80 "] {
            let shown = format!("{}{}", run.output, run.messages);
            assert!(!shown.contains(word), "{arguments:?}: {shown}");
        }
    }
}
