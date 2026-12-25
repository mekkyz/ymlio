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
    let place = Workplace::new(&[(".env", "")]);
    for (text, words) in [
        (
            "Z=1\nA=\"x\nB=1\nC=\"y\"\nD=1\n",
            "its quote is open from line 2 to line 4, and programs do not agree on text behind the closing quote",
        ),
        (
            "A='x\nB=1\nexport C='\nD=1\n",
            "its quote is open from line 1 to line 3, and the closing quote stands where the value of another name starts",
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
    let settings = "A=\"x=1\ny=2\"\nB=1\n";
    let note = "line 1: the old value went on to line 2, also over a line that looks like another name";
    for (change, after) in [
        (&["delete", ".env", "A"][..], "B=1\n"),
        (&["set", ".env", "A", "z"], "A=\"z\"\nB=1\n"),
    ] {
        place.write(".env", settings);
        place.run(change).says(0, &[note]);
        assert_eq!(place.read(".env"), after);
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
