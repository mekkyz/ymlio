//! The commands that also know `.env` files.

#[cfg(test)]
mod workplace;

use std::process::Command;
use workplace::Workplace;

const ENV: &str = "\
# The shop

# where it listens
export PORT=80 # public
SECRET=\"hunter2 x\"
URL=http://${HOST}/#hunter3
HOST='hunter4'

# only for tests
DEBUG=
";

fn place() -> Workplace {
    Workplace::new(&[
        (".env", ENV),
        ("api/.env.local", "PORT=81\nTOKEN=hunter5\n"),
        ("api/.env.example", "PORT=\nTOKEN=hunter6\n"),
        ("api/.env/x.yml", "PORT: 1\n"),
        (".envrc", "export PORT=1\n"),
        ("twice.env", "A=hunter7\nB=1\nA=hunter8\n"),
        ("open.env", "A=\"hunter9\nB=1\n"),
        ("odd.env", "hunter10 is lost\nA=1\n<<<<<<< main\nB=hunter11\n"),
        ("map.env", "PORT: 80\n"),
        ("a.yml", "PORT: 80\n"),
    ])
}

#[cfg(test)]
fn git(place: &Workplace, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.current_dir(place.path("")).env("HOME", place.home());
    command.args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]);
    let output = command.args(arguments).output().unwrap();
    assert!(output.status.success(), "{arguments:?} {output:?}");
}

#[test]
fn names_are_listed_without_values() {
    let place = place();
    let names = "PORT\nSECRET\nURL\nHOST\nDEBUG\n";
    assert_eq!(place.run(&["paths", ".env"]).output, names);
    assert_eq!(place.run(&[".env"]).output, names);
    let run = place.run(&["paths", "**/.env*"]);
    let expected = names.lines().zip([4, 5, 6, 7, 10]);
    let expected: String = expected.map(|(name, line)| format!(".env:{line}\t{name}\n")).collect();
    assert_eq!(
        run.output,
        expected + "api/.env.local:1\tPORT\napi/.env.local:2\tTOKEN\n"
    );
    run.says(0, &["api/.env.example is left out"]);
    let run = place.run(&["paths", ".env", "SECRET", "--format", "json"]);
    let entry = "\"path\": \"SECRET\", \"line\": 5, \"type\": \"str\", \"value\": null, \"data\": null}";
    assert!(run.output.contains(entry), "{}", run.output);
    assert_eq!(place.run(&["paths", "map.env"]).output, "PORT\t80\n");
    place.write("empty.env", "# nothing yet\n");
    assert_eq!(place.run(&["paths", "empty.env"]).output, "");
}

#[test]
fn get_shows_what_is_asked_for() {
    let place = place();
    for (arguments, expected) in [
        (vec!["get", ".env", "SECRET"], "hunter2 x\n"),
        (vec!["get", ".env:7"], "hunter4\n"),
        (vec!["get", "**/.env*", "PORT"], "80\n81\n"),
        (vec!["get", "**/.env.example", "TOKEN"], "hunter6\n"),
        (vec!["get", "api/.env.example", "TOKEN"], "hunter6\n"),
    ] {
        assert_eq!(place.run(&arguments).says(0, &[]).output, expected, "{arguments:?}");
    }
    place
        .run(&["get", ".env", "URL"])
        .says(0, &["line 6", "different ways"]);
    let run = place.run(&["get", "**/.env*", "PORT", "--format", "json"]);
    let has = |value: &str| {
        run.output
            .contains(&format!("\"value\": \"{value}\", \"data\": \"{value}\""))
    };
    assert!(has("80") && has("81"), "{}", run.output);
    let run = place.run(&["get", ".env", "DEBUG", "--format", "json"]);
    assert!(run.output.contains("\"value\": \"\", \"data\": \"\""), "{}", run.output);
}

#[test]
fn many_files_change_together_but_not_the_examples() {
    let place = place();
    let arguments = ["set", "**/.env*", "PORT", "8080"];
    place
        .run(&arguments)
        .says(0, &[".env:4", "api/.env.local:1", "api/.env.example"]);
    assert_eq!(place.read(".env"), ENV.replace("PORT=80", "PORT=8080"));
    assert_eq!(place.read("api/.env.local"), "PORT=8080\nTOKEN=hunter5\n");
    assert_eq!(place.read("api/.env.example"), "PORT=\nTOKEN=hunter6\n");
    assert_eq!(place.read("api/.env/x.yml"), "PORT: 1\n");
    assert_eq!(place.read(".envrc"), "export PORT=1\n");
    place
        .run(&["set", "**/.env*", "NEW", "1"])
        .says(2, &["none of the 2 files has NEW"]);
    let arguments = ["set", "**/.env*", "NEW", "1", "--create"];
    place
        .run(&arguments)
        .says(2, &["confq set '**/.env*' NEW <value> --create --where HOST"]);
    place
        .run(&[&arguments[..], &["--where", "HOST"]].concat())
        .says(0, &[".env:11  NEW  new"]);
    assert_eq!(place.read("api/.env.local"), "PORT=8080\nTOKEN=hunter5\n");
}

#[test]
fn delete_keeps_a_comment_for_a_group() {
    let place = place();
    place.run(&["delete", ".env", "PORT"]).says(0, &["comment above stays"]);
    assert_eq!(place.read(".env"), ENV.replace("export PORT=80 # public\n", ""));
    place.run(&["delete", ".env", "DEBUG"]).says(0, &[]);
    assert!(!place.read(".env").contains("only for tests"));
    place
        .run(&["delete", ".env", "HOST"])
        .says(0, &["line 5", "HOST is gone, but this value uses it"]);
    place.run(&["delete", "twice.env", "A"]).says(2, &["line 1", "line 3"]);
    place.run(&["delete", "twice.env:1"]).says(0, &[]);
    assert_eq!(place.read("twice.env"), "B=1\nA=hunter8\n");
}

#[test]
fn rename_names_the_values_that_use_the_old_name() {
    let place = place();
    place
        .run(&["rename", ".env", "HOST", "NAME"])
        .says(0, &["line 6", "still uses the old name"]);
    assert_eq!(place.read(".env"), ENV.replace("HOST='", "NAME='"));
    place
        .run(&["rename", ".env", "NAME", "PORT"])
        .says(2, &["PORT is there already, on line 4"]);
    place
        .run(&["rename", ".env", "NAME", "my-name"])
        .says(2, &["only letters, digits and _"]);
}

#[test]
fn lint_finds_double_names_and_lines_that_nobody_can_read() {
    let place = place();
    place.run(&["lint", ".env", "map.env"]).says(0, &["no findings"]);
    for (name, words) in [
        ("twice.env", "twice.env:3:1: A is there already on line 1"),
        ("open.env", "open.env:1:3: The quote"),
        ("odd.env", "odd.env:3:1: This line is left from a merge conflict"),
        ("odd.env", "odd.env:1:1: No program finds a name"),
    ] {
        let run = place.run(&["lint", name]);
        assert!(run.code == 1 && run.output.contains(words), "{name}: {}", run.output);
    }
}

#[test]
fn a_file_without_an_ending_is_not_read_like_the_other_one() {
    let place = Workplace::new(&[
        (".env", "PORT=80\nPASSWORD=hunter2\n"),
        (".npmrc", "_authToken=hunter2\n"),
        ("app.ini", "[server]\nport=80\n"),
        ("a.toml", "port = 80\n"),
    ]);
    for (old, new) in [
        (".env", "app.ini"),
        ("app.ini", ".env"),
        (".npmrc", "app.ini"),
        ("app.ini", ".npmrc"),
        (".env", ".npmrc"),
        (".env", "a.toml"),
    ] {
        for flags in [&[][..], &["--format", "json"]] {
            let run = place.run(&[&["diff", old, new], flags].concat());
            assert_eq!(run.code, 1, "{old} {new}: {}", run.messages);
            assert!(
                run.output.contains("PASSWORD") || run.output.contains("_authToken"),
                "{}",
                run.output
            );
            assert!(!(run.output + &run.messages).contains("hunter2"), "{old} {new}");
        }
    }
}

#[test]
fn diff_and_log_name_what_changed() {
    let place = place();
    place.write(
        "new.env",
        &ENV.replace("hunter2 x", "other").replace("DEBUG=", "MORE='1'"),
    );
    let run = place.run(&["diff", ".env", "new.env"]);
    assert_eq!((run.code, run.output.as_str()), (1, "~ SECRET\n- DEBUG\n+ MORE\n"));
    place.write("same.env", "A=1\n");
    place.write("quoted.env", "export A='1' # c\n");
    place
        .run(&["diff", "same.env", "quoted.env"])
        .says(0, &["no difference"]);
    git(&place, &["init", "-q"]);
    git(&place, &["add", "-f", ".env"]);
    git(&place, &["commit", "-qm", "first"]);
    place.write(".env", &ENV.replace("hunter2 x", "hunter12"));
    git(&place, &["commit", "-qam", "second"]);
    let run = place.run(&["log", ".env", "SECRET"]);
    run.says(0, &[]);
    assert!(
        run.output.contains("changed") && run.output.contains("second"),
        "{}",
        run.output
    );
    let run = place.run(&["log", ".env", "SECRET", "--patch"]);
    run.says(0, &["the lines of this file are not shown"]);
    assert!(run.output.contains(".env:5"), "{}", run.output);
}

/// The same password can still be in use.
#[test]
fn log_shows_no_value_from_the_time_when_the_file_was_yaml() {
    let place = Workplace::new(&[(".env", "PASS: hunter1\nPORT: 80\n")]);
    git(&place, &["init", "-q"]);
    for (number, text) in ["PASS: hunter2\nPORT: 80\n", "PASS=hunter2\nPORT=80\n"]
        .iter()
        .enumerate()
    {
        git(&place, &["add", "-f", ".env"]);
        git(&place, &["commit", "-qm", &number.to_string()]);
        place.write(".env", text);
    }
    git(&place, &["commit", "-qam", "last"]);
    for arguments in [
        vec!["log", ".env"],
        vec!["log", ".env", "PASS"],
        vec!["log", ".env", "", "--patch"],
        vec!["log", ".env", "PASS", "--format", "json", "--patch"],
    ] {
        let run = place.run(&arguments);
        run.says(0, &[]);
        assert!(
            run.output.contains("PASS") || run.output.contains("changed"),
            "{arguments:?}"
        );
        assert!(
            !format!("{}{}", run.output, run.messages).contains("hunter"),
            "{arguments:?}"
        );
    }
}

#[test]
fn other_commands_say_that_they_cannot() {
    let place = place();
    for arguments in [
        vec!["sort", ".env", ""],
        vec!["move", ".env", "PORT", "OTHER"],
        vec!["edit", ".env", "PORT"],
        vec!["set", ".env", "PORT", "1", "--yaml"],
        vec!["set", ".env", "PORT", "x:1", "--tag"],
        vec!["set", ".env", "PORT.x", "1", "--create"],
    ] {
        place.run(&arguments).says(2, &[".env"]);
        assert_eq!(place.read(".env"), ENV, "{arguments:?}");
    }
}

/// Runs everything, also with mistakes, and looks for the values in all that is printed.
#[test]
fn no_value_is_shown_unless_get_asks_for_it() {
    let place = place();
    git(&place, &["init", "-q"]);
    git(&place, &["add", "-f", ".env", "twice.env", "a.yml"]);
    git(&place, &["commit", "-qm", "first"]);
    place.write(".env", &ENV.replace("hunter2 x", "hunter13"));
    place.write(
        "new.env",
        &ENV.replace("hunter2 x", "hunter14").replace("hunter4", "hunter15"),
    );
    let calls = [
        "paths .env",
        "paths .env SECRET",
        "paths .env SECRET.x",
        "paths **/.env* --where SECRET=hunter13",
        "paths *.env",
        "paths .env --where SECRET=hunter99",
        "get .env SECRT",
        "get .env SECRET.x",
        "get open.env A",
        "get twice.env A",
        "get .env SECRET --where HOST=hunter98",
        "get .env",
        "set .env SECRET=hunter97",
        "set .env SECRET",
        "set .env SECRT hunter97",
        "set .env SECRET hunter97 PRT hunter96",
        "set .env SECRET.x hunter97",
        "set .env SECRET[0] hunter97",
        "set .env SECRET[+] hunter97",
        "set .env A-B hunter97",
        "set .env SECRET hunter97'\"$",
        "set .env SECRET hunter97 --dry-run",
        "set .env SECRET hunter97 --where HOST=hunter96",
        "set .env SECRET hunter97 --where HOTS=hunter4",
        "set .env SECRET hunter97 --where=HOST=hunter5",
        "set .env SECRET hunter97 --without HOST=hunter4",
        "set .env SECRET hunter97 --yaml",
        "set .env SECRET hunter97 --tag",
        "set .env SECRET hunter97 --text --yaml",
        "set .env SECRET hunter97 --document 7",
        "set .env SECRET hunter97 --creat",
        "set .env SECRET hunter97 --dryrun=hunter96",
        "set .env SECRET -hunter97",
        "set .env SECRET --hunter97",
        "set .env SECRET my hunter97",
        "set --dry-run .env --text SECRET hunter97'\"$",
        "set .env:5 hunter95",
        "set .env:3 hunter95",
        "set .env:99 hunter95",
        "set **/.env* SECRET hunter94 --dry-run",
        "set **/.env* SECRET hunter94 --create",
        "set **/.env* SCRET hunter94",
        "set **/.env* TOKEN hunter94",
        "set **/.env* TOKEN hunter94 --where PORT=hunter93",
        "set open.env A hunter94",
        "set twice.env A hunter94",
        "set .env NEW hunter92",
        "set .env SECRET hunter97",
        "set .env SECRET hunter97",
        "delete .env NEW --dry-run",
        "delete .env NEW",
        "delete twice.env A",
        "delete open.env A",
        "delete .env SECRT",
        "rename .env HOST PORT",
        "rename .env HOST NAME --dry-run",
        "rename .env HOST NAME",
        "lint *.env **/.env*",
        "lint odd.env open.env twice.env --repair",
        "lint odd.env --repair",
        "lint open.env --repair",
        "diff .env new.env",
        "diff new.env a.yml",
        "diff open.env .env",
        "log .env",
        "log .env SECRET",
        "log .env SECRET --patch",
        "log .env '' --patch",
        "log .env '' --comments",
        "log .env:5",
        "log twice.env",
        "validate .env",
        "check .env",
        "sort .env",
        "edit .env SECRET",
        "patch .env a.yml",
        "combine .env",
        "split .env out",
        "why .env SECRET",
        "view .env",
        "move .env SECRET OTHER",
        ".env",
        ".env:5",
    ];
    for call in calls {
        let words: Vec<&str> = call.split(' ').map(|word| word.trim_matches('\'')).collect();
        for format in [
            &[][..],
            &["--format", "json"],
            &["--format", "sarif"],
            &["--format", "gitlab"],
        ] {
            let arguments = [&words[..], format].concat();
            let run = place.run(&arguments);
            for shown in [&run.output, &run.messages] {
                assert!(!shown.contains("hunter"), "{arguments:?}\n{shown}");
                assert!(!shown.contains("panicked"), "{arguments:?}\n{shown}");
            }
        }
    }
}

/// bash runs the value of `A= value` as a command, and its error shows it.
/// The last line of a private key can end with `=`.
#[test]
fn the_end_of_a_private_key_is_no_name() {
    const KEY: &str =
        "A=1\nKEY=-----BEGIN KEY-----\nMIIhunter2\nhunter2/ab+c\nhunter2AbCdEf=\n-----END KEY-----\nB_2=\nC\nD=\n";
    let place = Workplace::new(&[(".env", KEY), (".env.two", &KEY.replace("AbCdEf=", "=="))]);
    for name in [".env", ".env.two"] {
        assert_eq!(
            place.run(&["paths", name]).says(0, &[]).output,
            "A\nKEY\nB_2\nD\n",
            "{name}"
        );
        place
            .run(&["get", name, "none"])
            .says(2, &["the keys are A, KEY, B_2, D"]);
        place.run(&["lint", name]).says(1, &["3 findings"]);
    }
    // a whole key on one line, and an empty value below it
    place.write(
        ".env",
        "KEY=\"-----BEGIN KEY-----\\nab\\n-----END KEY-----\"\nEmpty=\nC\nDebug=\n",
    );
    assert_eq!(place.run(&["paths", ".env"]).says(0, &[]).output, "KEY\nEmpty\nDebug\n");
}

#[test]
fn a_new_value_stands_directly_behind_the_sign() {
    let place = Workplace::new(&[(".env", "")]);
    for (before, value, after) in [
        ("A= \nB=1\n", "x", "A=x\nB=1\n"),
        ("A= # c\n", "x", "A=x # c\n"),
        ("A=\t# c\n", "x y", "A='x y' # c\n"),
        ("A= old # c\n", "x", "A=x # c\n"),
        ("A= old # c\n", "", "A='' # c\n"),
        ("A= \"old\"\n", "x", "A=\"x\"\n"),
        ("export A = old\n", "x", "export A=x\n"),
        ("export A =\"old\" # c\n", "x", "export A=\"x\" # c\n"),
        // bash runs A here, and not the value
        ("A = old\n", "x", "A = x\n"),
    ] {
        place.write(".env", before);
        place.run(&["set", ".env", "A", value]).says(0, &["changed .env"]);
        assert_eq!(place.read(".env"), after, "{before}");
    }
}

#[test]
fn a_quote_that_is_probably_never_closed_stops_a_change() {
    const CLOSED_ON_3: &str = "the quote on line 1 is closed only on line 3, probably by the wrong one";
    let place = Workplace::new(&[(".env", "")]);
    for (text, words) in [
        (
            "Z=1\nA=\"x\nB=1\nC=\"y\"\nD=1\n",
            "the quote on line 2 is closed only on line 4, probably by the wrong one\n\n  tip: close the quote on line 2 \
             first\n",
        ),
        ("A='x\nB=1\nexport C='\nMIIB\nEND'\nD=1\n", CLOSED_ON_3),
        ("A = \"x\nB = 1\nC = \"\nMIIB\nEND\"\nD = 1\n", CLOSED_ON_3),
        // a quote of the other kind hides one
        ("A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD='ab\"12'\n", CLOSED_ON_3),
        // the same lines are strange with and without the quote
        ("A=\"x\nB=1\nC=\"$B\"/y\nD=\"#fff\"\n", CLOSED_ON_3),
        ("A=\"x\nB=1\nC=\"\nD='y'\nE='z'\"\nF=1\n", CLOSED_ON_3),
        // the quote on line 5 can be the one without an end too
        (
            "A='x\nB=1\nC='\nk=1\nE='\nD=\"'\"\n",
            "it is not clear if the value on line 1 really goes on to line 3",
        ),
        // bash finds an end for every quote
        (
            "A=\"x\nB=1\nC=\"\nZm9v=\"\nD=\" # y\"\n",
            "it is not clear if the value on line 1 really goes on to line 3\n\n  tip: check the quotes on line 1 and on \
             line 3 first\n",
        ),
        (
            "A=\"[s]\nB=\"x\"\nC=1\"\nD=1\n",
            "it is not clear if the value on line 1 really goes on to line 2",
        ),
        (
            "A=\"x\nB=\"\n-----BEGIN KEY-----\nMIIB+/x\n-----END KEY-----\nD=1\n",
            "it is not clear if the value on line 1 really goes on to line 2",
        ),
        // this one can be right, but it can also hide a line of its own
        (
            "A='x\nB=1\nexport C='\nD=1\n",
            "its quote is open from line 1 to line 3, and the closing quote stands where the value of another name can start",
        ),
        (
            "A=\"x\nB=1\ny\"z\nD=1\n",
            "its quote is open from line 1 to line 3, and programs do not agree on text behind the closing quote",
        ),
        (
            "A=\"x\\\"\nB=2\"\n",
            "from line 1 to line 2, and programs do not agree on \\ before a quote",
        ),
        ("A=x\\\nB=1\n", ""),
        ("P=x\\\nA=1\n", "do not agree where it ends (line 2)"),
        ("A=`x\nB=1`\n", ""),
    ] {
        place.write(".env", text);
        for change in [&["delete", ".env", "A"][..], &["set", ".env", "A", "new"]] {
            place.run(change).says(2, &["A cannot be changed safely: ", words]);
            assert_eq!(place.read(".env"), text, "{change:?}");
        }
    }
    // a key file, and a value with settings of its own
    let key = "A=\"-----BEGIN KEY-----\nMIIBozCC\nZm9vYg==\n-----END KEY-----\"\nB=1\n";
    place.write(".env", key);
    let run = place.run(&["delete", ".env", "A"]);
    run.says(0, &["4 lines removed"]);
    assert!(!run.messages.contains("note"), "{}", run.messages);
    let note = "line 1: the old value went on to line 2, also over a line that looks like another name";
    for settings in [
        "A=\"x=1\ny=2\"\nB=1\n",
        "A=\"x = 1\ny = 2\"\nB=1\n",
        "A=\"[s]\ny = \"\nB=1\n",
    ] {
        for (change, after) in [
            (&["delete", ".env", "A"][..], "B=1\n"),
            (&["set", ".env", "A", "z"], "A=\"z\"\nB=1\n"),
        ] {
            place.write(".env", settings);
            place.run(change).says(0, &[note]);
            assert_eq!(place.read(".env"), after);
        }
    }
}

#[test]
fn a_name_inside_of_an_open_quote_is_not_added_a_second_time() {
    const OPEN: &str = "HOST=\"hunter1\nPORT=1\nUSER=\"hunter2\"\nPOTR=1\n";
    let place = Workplace::new(&[(".env", OPEN), ("api/.env", "POTR=1\n")]);
    let message = |name: &str, line: usize| {
        format!(
            "{name} is on line {line}, but the quote on line 1 is closed only on line 3, probably by the wrong \
             one\n\n  tip: close the quote on line 1 first\n"
        )
    };
    for (change, name, line) in [
        // without this, PORT looks like a typo of POTR
        (&["set", ".env", "PORT", "hunter3"][..], "PORT", 2),
        (&["set", ".env", "USER", "hunter3"], "USER", 3),
        (&["set", ".env", "PORT", "hunter3", "--create"], "PORT", 2),
        (&["set", ".env", "POTR", "2", "PORT", "hunter3"], "PORT", 2),
        (&["set", ".env", "NEW", "2", "USER", "hunter3", "--dry-run"], "USER", 3),
        (
            &["set", ".env", "PORT", "hunter3", "--create", "--where", "POTR=1"],
            "PORT",
            2,
        ),
        (
            &["set", "**/.env*", "PORT", "hunter3", "--create", "--where", "POTR"],
            "PORT",
            2,
        ),
        (&["rename", ".env", "POTR", "PORT"], "POTR cannot be renamed: PORT", 2),
        (&["rename", ".env", "HOST", "USER"], "HOST cannot be renamed: USER", 3),
        (&["rename", ".env:4", "USER"], "POTR cannot be renamed: USER", 3),
        (
            &["rename", "**/.env*", "POTR", "PORT"],
            "POTR cannot be renamed: PORT",
            2,
        ),
    ] {
        let run = place.run(change);
        run.says(2, &[&format!("error: .env: {}", message(name, line))]);
        assert!(!run.messages.contains("hunter"), "{}", run.messages);
        assert_eq!(place.read(".env"), OPEN, "{change:?}");
        assert_eq!(place.read("api/.env"), "POTR=1\n", "{change:?}");
    }
    let lint = place.run(&["lint", ".env"]);
    let words = ".env:1:6: The quote that opens here is closed only on line 3, probably by the wrong one.";
    assert!(
        lint.says(1, &["1 finding"]).output.starts_with(words),
        "{}",
        lint.output
    );
    // a name that stands below too has a message of its own
    let double = format!("{OPEN}PORT=2\nPORT=3\n");
    place.write(".env", &double);
    for change in [
        &["set", ".env", "PORT", "4"][..],
        &["set", ".env", "PORT", "4", "--create"],
    ] {
        place
            .run(change)
            .says(2, &["error: .env: the key PORT appears twice, on line 5 and on line 6"]);
        assert_eq!(place.read(".env"), double);
    }
    let closed = OPEN.replace("hunter1", "hunter1\"");
    place.write(".env", &closed);
    place
        .run(&["set", ".env", "PORT", "2"])
        .says(0, &[".env:2  PORT  changed"]);
    assert_eq!(place.read(".env"), closed.replace("PORT=1", "PORT=2"));
}

/// It can be a text of the other kind that closes it, and the misreading can go on below it.
#[test]
fn the_quote_that_is_missing_is_named_and_no_other_one() {
    let place = Workplace::new(&[]);
    for (text, name, line, last) in [
        ("A='x\nB=1\nC=\"Hello\nit's fine\nbye\"\nD=1\n", "B", 2, 4),
        ("A=\"x\nB=1\nC='\n5\" wide\n'\nD=1\n", "B", 2, 4),
        (
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9vYmFy=\"\nUSER=1\nD=\"y\"\nE=1\n",
            "USER",
            6,
            3,
        ),
    ] {
        let words = format!(
            "{name} is on line {line}, but the quote on line 1 is closed only on line {last}, probably by the \
             wrong one\n\n  tip: close the quote on line 1 first\n"
        );
        place.write(".env", text);
        for change in [&["set", ".env", name, "2"][..], &["rename", ".env", "A", name]] {
            let run = place.run(change);
            run.says(2, &[&words]);
            assert!(!run.messages.contains("Zm9v"), "{}", run.messages);
            assert_eq!(place.read(".env"), text, "{change:?}");
        }
        // no other line, because it belongs to a value as soon as the quote is there
        let lint = place.run(&["lint", ".env"]);
        let words =
            format!(".env:1:3: The quote that opens here is closed only on line {last}, probably by the wrong one.");
        assert!(
            lint.says(1, &["1 finding "]).output.starts_with(&words),
            "{}",
            lint.output
        );
    }
}

#[test]
fn a_value_in_doubt_is_not_called_wrong_if_bash_reads_the_file() {
    const OPEN: &str = "HOST=\"db\nPORT=1\nSIZE=5\" wide\nD=1\n";
    let place = Workplace::new(&[(".env", OPEN)]);
    let words = "it is not clear if the value on line 1 really goes on to line 3\n\n  tip: check the quotes on line 1 and on \
                 line 3 first\n";
    place
        .run(&["set", ".env", "PORT", "2"])
        .says(2, &["PORT is on line 2, but ", words]);
    place
        .run(&["delete", ".env", "HOST"])
        .says(2, &["HOST cannot be changed safely: ", words]);
    let lint = place.run(&["lint", ".env"]);
    let words = ".env:1:6: It is not clear if the value in this quote really goes on to line 3. Check the quotes on both lines.";
    assert!(
        lint.says(1, &["1 finding "]).output.starts_with(words),
        "{}",
        lint.output
    );
    assert_eq!(place.read(".env"), OPEN);
    place.run(&["set", ".env", "D", "2"]).says(0, &[".env:4  D  changed"]);
    // bash joins these texts, and other programs find PORT on line 2
    place.write(".env", "CONFIG=\"[s]\nPORT=\"$X\"\nHOST=y\"\nB=1\n");
    place.run(&["set", ".env", "PORT", "2"]).says(
        2,
        &["PORT is on line 2, but it is not clear if the value on line 1 really goes on to line 2"],
    );
}

/// Only one quote is missing, but nobody knows on which of the two lines.
#[test]
fn every_line_that_can_have_the_open_quote_is_named() {
    let place = Workplace::new(&[(".env", "")]);
    let unclear = |line: usize, last: usize| {
        format!(".env:{line}:3: It is not clear if the value in this quote really goes on to line {last}.")
    };
    place.write(".env", "A=\"B=\nC=\"\nD=\"\nE=1\nF=\"y\"\n");
    let lint = place.run(&["lint", ".env"]);
    lint.says(1, &["2 findings "]);
    assert!(lint.output.contains(&unclear(1, 2)) && lint.output.contains(&unclear(3, 5)));
    for (name, line, last) in [("A", 1, 2), ("D", 3, 5)] {
        let words = format!("it is not clear if the value on line {line} really goes on to line {last}");
        place.run(&["delete", ".env", name]).says(2, &[&words]);
    }
    for (text, line, words) in [
        (
            "A=\"B=\nC=\"\nD=\"\nMIIB\nE=1\n",
            3,
            "this value or of the one on line 1 is",
        ),
        (
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\n",
            1,
            "this value or of the one on line 5 is",
        ),
        ("A=\"B=\nC=\"\nD=\"\nMIIB\nZm9v==\n", 3, "this value is"),
    ] {
        place.write(".env", text);
        let words = format!("he quote at the start of {words} never closed");
        place
            .run(&["set", ".env", "E", "2"])
            .says(2, &[&format!("error: .env: line {line}, column 3: t{words}\n")]);
        let lint = place.run(&["lint", ".env"]).says(1, &["1 finding "]).output.clone();
        let start = format!(".env:{line}:3: T{words}, so no program reads what is meant. Add the missing quote.");
        assert!(lint.starts_with(&start), "{lint}");
    }
}

#[test]
fn a_name_that_is_hidden_in_an_open_quote_too_is_not_changed() {
    const OPEN: &str = "PORT=1\nHOST=\"hunter1\nPORT=2\nUSER=\"hunter2\"\nD=1\n";
    let place = Workplace::new(&[(".env", OPEN)]);
    let words = "PORT is on line 3 too, but the quote on line 2 is closed only on line 4, probably by the wrong one\n\n  \
                 tip: close the quote on line 2 first\n";
    for change in [
        &["set", ".env", "PORT", "3"][..],
        &["set", ".env:1", "3"],
        &["delete", ".env", "PORT"],
        &["delete", ".env:1"],
        &["rename", ".env", "PORT", "E"],
        &["rename", ".env:1", "E"],
    ] {
        place.run(change).says(2, &[words]);
        assert_eq!(place.read(".env"), OPEN, "{change:?}");
    }
    place.run(&["set", ".env", "D", "2"]).says(0, &[".env:5  D  changed"]);
    let note = "note: .env: line 1: the name is there once more in a value, and it is not clear where the quote of that value is closed";
    place.run(&["get", ".env", "PORT"]).expect(0, "1\n", &[note]);
}

/// Every command names its line, also in one of many files.
#[test]
fn a_name_that_is_hidden_in_an_open_quote_is_not_called_missing() {
    const OPEN: &str = "HOST=\"db\nPORT=1\nKEY=\"\nMIIBozCC/x\nMIIEvQIBADANBgkqhkiG\nZm9vYmFyYmF6cXV4Zm8=\"\nD=\"x\"\n";
    let place = Workplace::new(&[("a/.env", OPEN), ("b/.env", "PORT=2\n")]);
    let words =
        "error: a/.env: PORT is on line 2, but the quote on line 1 is closed only on line 3, probably by the wrong one";
    for change in [
        &["get", "a/.env", "PORT"][..],
        &["delete", "a/.env", "PORT"],
        &["rename", "a/.env", "PORT", "X"],
        &["rename", "a/.env", "PORT", "D"],
        &["set", "**/.env", "PORT", "3"],
        &["delete", "**/.env", "PORT"],
        &["rename", "**/.env", "PORT", "X"],
    ] {
        place.run(change).says(2, &[words]);
        assert_eq!(place.read("a/.env"), OPEN, "{change:?}");
        assert_eq!(place.read("b/.env"), "PORT=2\n", "{change:?}");
    }
    // a line of the private key is no name
    let run = place.run(&["delete", "a/.env", "NOPE"]);
    run.says(2, &["a/.env: there is nothing at NOPE: the keys are HOST\n"]);
}

/// It looks like a comment above the next name.
#[test]
fn the_last_line_of_a_value_can_start_like_a_comment() {
    let place = Workplace::new(&[]);
    for (before, after) in [
        ("A=\"x\n# y\"\nB=1\nC=1\n", "A=\"x\n# y\"\nC=1\n"),
        ("A='x\n# y'\n# z\nB=1\n\nC=1\n", "A='x\n# y'\n\nC=1\n"),
    ] {
        place.write(".env", before);
        place.run(&["delete", ".env", "B"]).says(0, &["changed .env"]);
        assert_eq!(place.read(".env"), after);
    }
}

#[test]
fn a_name_inside_of_a_closed_value_is_a_new_one() {
    let place = Workplace::new(&[]);
    for text in [
        "KEY=\"-----BEGIN KEY-----\nMIIBozCC\nPORT=\n-----END KEY-----\"\nB=1\n",
        "JSON='{\n  \"a\": \"\nPORT=1\n\"}'\nB=1\n",
        "SCRIPT=\"\nPORT=1\nrun $PORT\n\" # c\nB=1\n",
        "CONFIG=\"[s]\nPORT=1\nHOST=\"\nB=1\n",
        "TEMPLATE='HOST=\nPORT=' # it's\nB=1\n# don't\n",
        "A=\"x\nPORT=\ny\"z\nB=1\n",
        // a comment has a quote too
        "TEMPLATE=\"HOST=\nPORT=\"\n# the disk is 5\"\nB=1\n",
        // the quote behind B has another kind
        "TEMPLATE='HOST=\nPORT='\nB=1\nSIZE=5\"\n",
    ] {
        place.write(".env", text);
        place.run(&["lint", ".env"]).says(0, &["no findings"]);
        for (change, after) in [
            (&["set", ".env", "PORT", "2"][..], format!("{text}PORT=2\n")),
            (&["set", ".env", "PORT", "2", "--create"], format!("{text}PORT=2\n")),
            (&["rename", ".env", "B", "PORT"], text.replace("\nB=1", "\nPORT=1")),
        ] {
            place.write(".env", text);
            place.run(change).says(0, &["changed .env"]);
            assert_eq!(place.read(".env"), after, "{change:?}");
        }
    }
}

#[test]
fn an_empty_value_does_not_become_the_comment_behind_it() {
    let place = Workplace::new(&[]);
    for (before, after) in [
        ("A=x # one\n", "A='' # one\n"),
        ("A=x\t# one\nB=1\n", "A=''\t# one\nB=1\n"),
        ("A='x' # one\n", "A='' # one\n"),
        ("A=x\n# one\n", "A=\n# one\n"),
        ("A= # one\n", "A= # one\n"),
    ] {
        place.write(".env", before);
        place.run(&["set", ".env", "A", ""]).says(0, &[]);
        assert_eq!(place.read(".env"), after);
        place.run(&["get", ".env", "A"]).expect(0, "\n", &[]);
    }
}

#[test]
fn a_sign_that_only_some_programs_take_for_a_comment_is_no_surprise() {
    let place = Workplace::new(&[(".env", "")]);
    for text in ["A=\"x\"#c\n", "A='x'#c\n"] {
        place.write(".env", text);
        let words = "programs do not agree on a # directly behind the closing quote";
        place.run(&["set", ".env", "A", "y"]).says(2, &[words]);
        assert_eq!(place.read(".env"), text);
        assert_eq!(place.run(&["get", ".env", "A"]).says(0, &[words]).output, "x\n");
    }
    place.write(".env", "A=x#c\nB=x # c\n");
    let note = "line 1: some programs start a comment at the # in the old value, and it is gone too";
    place.run(&["set", ".env", "A", "y"]).says(0, &[note]);
    let run = place.run(&["set", ".env", "B", "y"]);
    assert!(!run.messages.contains("note"), "{}", run.messages);
    assert_eq!(place.read(".env"), "A=y\nB=y # c\n");
}

#[test]
fn a_note_names_a_line_whose_quote_is_open_for_bash() {
    let place = Workplace::new(&[
        (".env", "A=it's\nB=1\nC='hunter2'\nD=2\n"),
        ("fine.env", "A=\"it's\" # don't\nB=1\n"),
    ]);
    let note =
        |name: &str| format!("line 1: a quote is open there for bash, so it reads {name} as a part of this value\n");
    for (arguments, name) in [
        (&["set", ".env", "B", "2"][..], "B"),
        (&["set", ".env", "NEW", "2"], "NEW"),
        (&["rename", ".env", "B", "E"], "E"),
        (&["delete", ".env", "E"], "E"),
    ] {
        let ran = place.run(arguments);
        ran.says(0, &[&note(name)]);
        assert!(
            !ran.messages.contains("it's") && !ran.messages.contains("hunter2"),
            "{}",
            ran.messages
        );
    }
    for arguments in [
        // C closes the quote, and the one in A can go
        &["set", ".env", "A", "1"][..],
        &["set", ".env", "D", "3"],
        &["set", "fine.env", "B", "2"],
    ] {
        let ran = place.run(arguments);
        assert!(ran.code == 0 && !ran.messages.contains("bash"), "{}", ran.messages);
    }
}
