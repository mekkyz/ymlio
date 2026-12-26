//! Commands for several files: split, combine, check, diff and lint.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

#[test]
fn the_circle_of_split_change_and_combine() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let back = "the way back: confq combine services --into compose.yml --at services";
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
        .expect(0, "", &["created services/web.yml\ncreated services/db.yml", back]);
    place.run(&["split", "compose.yml:2", "-o", "services"]).expect(
        0,
        "",
        &["nothing to do, the parts are there already (2 files)", back],
    );
    let combine = ["combine", "services", "--into", "compose.yml", "--at", "services"];
    place
        .run(&combine)
        .expect(0, "", &["compose.yml stays as it is, nothing is different"]);
    assert_eq!(place.read("compose.yml"), COMPOSE);
    place.write(
        "services/web.yml",
        &place.read("services/web.yml").replace("1.25", "1.29"),
    );
    place.run(&["check", "compose.yml:2", "services"]).expect(
        1,
        "services/web.yml: ~ image: nginx:1.25 -> nginx:1.29\n",
        &["1 of 2 parts is missing or different"],
    );
    place.run(&[&combine[..], &["-n"]].concat()).says(
        0,
        &[
            "replaced: services.web (line 4) with services/web.yml",
            "nothing was written",
        ],
    );
    place.run(&combine).expect(
        0,
        "",
        &["changed compose.yml (1 line changed, 9 stay exactly as they are)"],
    );
    assert_eq!(place.read("compose.yml"), COMPOSE.replace("1.25", "1.29"));
    std::fs::remove_file(place.path("services/db.yml")).unwrap();
    place.run(&combine).expect(
        2,
        "",
        &["the part db.yml is missing", "--delete --dry-run shows what would go"],
    );
    place.run(&[&combine[..], &["--delete"]].concat()).expect(
        0,
        "",
        &["removed: services.db (line 10), because services/db.yml is gone"],
    );
}

#[test]
fn combine_says_how_parts_get_back_into_their_file() {
    let whole = "info: {title: x}\npaths:\n  /a: {get: 1}\n  /b: {get: 2}\ntags: [t]\n";
    let place = Workplace::new(&[("api.yml", whole), ("other.yml", "# mine\nx: 1\ny: {z: 1}\n")]);
    for (folder, at) in [("parts", &["--at", "paths"][..]), ("all", &[])] {
        place
            .run(&[&["split", "api.yml", "-o", folder][..], at].concat())
            .expect(0, "", &[]);
        let back = [&["combine", folder, "--into", "api.yml"][..], at].concat();
        let ran = place.run(&["combine", folder, "-o", "api.yml"]);
        ran.expect(
            2,
            "",
            &[
                &format!("tip: confq {} puts the parts back into it\n", back.join(" ")),
                "--force overwrites it",
            ],
        );
        place.run(&back).says(0, &[]);
        let ran = place.run(&["combine", folder, "-o", "other.yml"]);
        ran.says(2, &["--force overwrites it"]);
        assert!(!ran.messages.contains("--into"), "{}", ran.messages);
    }
    assert_eq!(place.read("api.yml"), whole);
}

#[test]
fn check_says_how_to_go_on() {
    let compose = "services:\n  web: {a: 1}\n  db: {a: 1}\n";
    let place = Workplace::new(&[("compose.yml", compose)]);
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "parts"])
        .expect(0, "", &[]);
    place
        .run(&["check", "compose.yml", "parts"])
        .expect(1, "parts/services.yml: the file is missing\nparts/db.yml: the file has no entry in compose.yml\nparts/web.yml: the file has no entry in compose.yml\n", &["tip: use the same --at, --by and --name as for the split, here probably confq check compose.yml parts --at services\n"]);
    place.write("parts/web.yml", "{a: 2}\n");
    let said = [
        "tip: confq combine parts --into compose.yml --at services puts the parts into compose.yml",
        "tip: confq split compose.yml -o parts --force --at services writes the parts again",
    ];
    place
        .run(&["check", "compose.yml", "parts", "--at", "services"])
        .expect(1, "parts/web.yml: ~ a: 1 -> 2\n", &said);
    place
        .run(&["split", "compose.yml", "-o", "parts", "--force", "--at", "services"])
        .expect(0, "", &[]);
    place
        .run(&["check", "compose.yml", "parts", "--at", "services"])
        .expect(0, "", &["compose.yml fits, 2 parts checked"]);
}

/// Windows and macOS take both names for one file.
#[cfg(target_os = "linux")]
#[test]
fn a_part_with_another_capital_letter_is_never_ignored() {
    let place = Workplace::new(&[("c.yml", "s:\n  web:\n    image: a\n")]);
    place
        .run(&["split", "c.yml", "--at", "s", "-o", "q"])
        .expect(0, "", &[]);
    place.write("q/WEB.yml", "image: BIG\n");
    let said = "q/WEB.yml: differs from q/web.yml only in capital letters, rename it";
    place
        .run(&["check", "c.yml", "q", "--at", "s"])
        .expect(1, &format!("{said}\n"), &["1 file in q is new"]);
    place
        .run(&["combine", "q", "--into", "c.yml", "--at", "s"])
        .expect(2, "", &[said]);
    assert_eq!(place.read("c.yml"), "s:\n  web:\n    image: a\n");
    // the part itself has another name now
    std::fs::remove_file(place.path("q/web.yml")).unwrap();
    place.run(&["check", "c.yml", "q", "--at", "s"]).expect(
        1,
        "q/web.yml: the file is missing\nq/WEB.yml: differs from q/web.yml only in capital letters, rename it\n",
        &[],
    );
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_away_is_named() {
    use std::os::unix::fs::symlink;
    let place = Workplace::new(&[
        ("project/a.yml", "x: 1\ny: 2\n"),
        ("out/b.yml", "p: 1\n"),
        ("project/in/c.yml", "p: 1\n"),
    ]);
    symlink("../out", place.path("project/services")).unwrap();
    symlink("../out/b.yml", place.path("project/b.yml")).unwrap();
    symlink("in", place.path("project/inside")).unwrap();
    let run = |arguments: &[&str]| {
        let output = place
            .command(arguments)
            .current_dir(place.path("project"))
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let out = place.path("out").canonicalize().unwrap();
    let said = run(&["split", "a.yml", "-o", "services"]);
    assert!(
        said.contains(&format!(
            "note: services leads through a link to {}, the files are there",
            out.display()
        )),
        "{said}"
    );
    let said = run(&["set", "b.yml", "p", "2"]);
    assert!(
        said.contains(&format!(
            "note: b.yml leads through a link to {}/b.yml, the file is there",
            out.display()
        )),
        "{said}"
    );
    let link = std::fs::symlink_metadata(place.path("project/b.yml")).unwrap();
    assert!(link.is_symlink() && place.read("out/b.yml") == "p: 2\n");
    assert!(!run(&["set", "inside/c.yml", "p", "2"]).contains("leads through a link"));
}

#[test]
fn combine_overwrites_only_its_own_results() {
    let place = Workplace::new(&[
        ("conf/dev.yml", "port: 1\n"),
        ("conf/prod.yml", "port: 2\n"),
        ("hand.yml", "# by hand\nowner: ada # call her first\n"),
        ("short.yml", "dev:\n  owner: ada\nprod:\n  owner: sam\n"),
        ("notes.txt", "call the bakery\n"),
        ("conf/index.yml", "dev:\n  owner: ada\n"),
    ]);
    let before = place.all();
    for output in ["hand.yml", "short.yml", "notes.txt"] {
        let said = format!("error: {output} exists and is not from confq, so it stays as it is");
        let tip = format!("confq combine conf/dev.yml conf/prod.yml -o {output} --force overwrites it");
        place
            .run(&["combine", "conf/dev.yml", "conf/prod.yml", "-o", output])
            .expect(2, "", &[&said, &tip]);
        place.run(&["combine", "conf/dev.yml", "conf/prod.yml", output]).expect(
            2,
            "",
            &[&said, "name the output with -o"],
        );
    }
    place.run(&["combine", "conf", "-o", "conf/index.yml"]).expect(
        2,
        "",
        &["conf/index.yml is the output and also one of the inputs"],
    );
    assert_eq!(place.all(), before);

    let more: [&[&str]; 3] = [&[], &["--short-keys"], &["--documents"]];
    for (number, more) in more.into_iter().enumerate() {
        let output = format!("all-{number}.yml");
        let combine = [&["combine", "conf/dev.yml", "conf/prod.yml", "-o", &output], more].concat();
        place.run(&combine).expect(0, "", &[&format!("created {output}")]);
        place.write("conf/dev.yml", &format!("port: 1{number}\n"));
        let trial = place.run(&[&combine[..], &["--dry-run"]].concat());
        assert!(
            trial.code == 0 && trial.output.contains(&format!("port: 1{number}\n")),
            "{}",
            trial.messages
        );
        assert!(!place.read(&output).contains(&format!("port: 1{number}")));
        place
            .run(&combine)
            .expect(0, "", &[&format!("changed {output} (1 line changed")]);
    }
    place
        .run(&["combine", "conf/dev.yml", "conf/prod.yml", "-o", "hand.yml", "--force"])
        .expect(0, "", &["changed hand.yml"]);
}

#[test]
fn combine_names_what_would_be_lost() {
    let old = "app.yml:\n    port: 1\ndb.yml:\n    user: a\n";
    let place = Workplace::new(&[
        ("app.yml", "port: 80\n"),
        ("db.yml", "user: shop\n"),
        (
            "all.yml",
            "# by hand\napp.yml:\n  port: 80\nmail.yml:\n  # ask Ada\n  size: 5\nnotes.txt:\n  __RAW: |\n    milk\n",
        ),
        (
            "short.yml",
            "app:\n  port: 80\n# mine\ndb: # yours\n  user: ada # here\n",
        ),
        ("equal.yml", "app:\n  port: 80\nweb:\n  port: 80\n"),
        ("stream.yml", "port: 80\n---\nuser: ada\n---\nsize: 5\n"),
        ("old.yml", old),
        ("older.yml", &format!("{old}mail.yml:\n    size: 5\n")),
        (
            "other.yml",
            &old.replace("app.yml", "port.yml").replace("db.yml", "user.yml"),
        ),
    ]);
    let before = place.all();
    let comment = "tip: write the comment into one of the files, then it stays";
    for (output, more, lost, tip) in [
        (
            "all.yml",
            None,
            "mail.yml, notes.txt, the comment \"# by hand\"",
            comment,
        ),
        (
            "short.yml",
            Some("--short-keys"),
            "the comment \"# mine\", the comment \"# yours\"",
            comment,
        ),
        ("equal.yml", Some("--short-keys"), "web", ""),
        ("older.yml", None, "mail.yml", ""),
        (
            "other.yml",
            None,
            "port.yml, user.yml",
            "tip: confq combine app.yml db.yml -o other.yml --extend adds the files at the end and keeps the rest",
        ),
        ("stream.yml", Some("--documents"), "document 2, document 3", ""),
    ] {
        let combine: Vec<_> = ["combine", "app.yml", "db.yml", "-o", output]
            .into_iter()
            .chain(more)
            .collect();
        let said = format!("error: {output} stays as it is, because this would be lost: {lost}\n");
        let force = format!(
            "tip: {} --force overwrites it",
            ["confq"].iter().chain(&combine).copied().collect::<Vec<_>>().join(" ")
        );
        let ran = place.run(&combine);
        ran.expect(2, "", &[&said, tip, &force]);
        assert_eq!(ran.messages.contains("--extend"), tip.contains("--extend"), "{output}");
        place
            .run(&[&combine[..], &["--dry-run"]].concat())
            .expect(2, "", &[&said]);
    }
    place.run(&["combine", "app.yml", "db.yml", "all.yml"]).expect(
        2,
        "",
        &[
            "lost: mail.yml, notes.txt",
            "tip: if all.yml is an input, name the output with -o\n",
        ],
    );
    assert_eq!(place.all(), before);
    // the advice works
    place
        .run(&["combine", "app.yml", "db.yml", "-o", "other.yml", "--extend"])
        .expect(0, "", &["changed other.yml"]);
    assert!(place.read("other.yml").contains("user.yml:\n    user: a\n"));
    place
        .run(&["combine", "app.yml", "-o", "older.yml", "--extend"])
        .expect(
            2,
            "",
            &[
                "nothing was added to older.yml: app.yml: the key \"app.yml\" is already there",
                "tip: only new files can be added, leave this one out",
            ],
        );
    let combine = ["combine", "app.yml", "db.yml", "-o", "short.yml", "--short-keys"];
    place.write("db.yml", "# mine\n# yours\nuser: shop\n");
    place.run(&combine).expect(0, "", &["changed short.yml"]);
    place.write("db.yml", "user: shop\n");
    // the same parts
    place
        .run(&["combine", "app.yml", "db.yml", "-o", "old.yml"])
        .expect(0, "", &["changed old.yml"]);
    place
        .run(&["combine", "app.yml", "db.yml", "-o", "all.yml", "--force"])
        .expect(0, "", &["changed all.yml"]);
    assert_eq!(place.read("all.yml"), "app.yml:\n  port: 80\ndb.yml:\n  user: shop\n");
}

#[test]
fn combine_renews_its_result_until_a_part_is_gone() {
    let place = Workplace::new(&[
        ("c/a.yml", "# one\n\n1 # two\n# three\n"),
        ("c/b.yml", "b: 1\n"),
        ("c/d.yml", "x: 1\n"),
    ]);
    let more: [&[&str]; 3] = [&[], &["--short-keys"], &["--documents"]];
    for more in more {
        place.write("c/a.yml", "# one\n\n1 # two\n# three\n");
        place.write("c/b.yml", "b: 1\n");
        let combine = [&["combine", "c", "-o", "all.yml"], more].concat();
        place.run(&combine).expect(0, "", &["created all.yml"]);
        place.write("c/a.yml", "2\n");
        place.run(&combine).expect(0, "", &["changed all.yml"]);
        std::fs::remove_file(place.path("c/b.yml")).unwrap();
        place
            .run(&combine)
            .expect(2, "", &["all.yml stays as it is, because this would be lost: "]);
        std::fs::remove_file(place.path("all.yml")).unwrap();
    }
    // without the first file, the other documents get new numbers
    let combine = ["combine", "c", "-o", "all.yml", "--documents"];
    place.run(&combine).expect(0, "", &["created all.yml"]);
    std::fs::remove_file(place.path("c/a.yml")).unwrap();
    place.run(&combine).expect(2, "", &["would be lost: document 1\n"]);
    place.write("c/a.yml", "2\n");
    // the result is in the folder with the parts
    place.write("c/b.yml", "b: 1\n");
    let combine = ["combine", "c", "-o", "c/all.yml"];
    place.run(&combine).expect(0, "", &["created c/all.yml"]);
    std::fs::remove_file(place.path("c/b.yml")).unwrap();
    place
        .run(&combine)
        .expect(2, "", &["c/all.yml stays as it is, because this would be lost: b.yml"]);
    place
        .run(&[&combine[..], &["--force"]].concat())
        .expect(0, "", &["changed c/all.yml"]);
    assert_eq!(place.read("c/all.yml"), "a.yml: 2\nd.yml:\n  x: 1\n");
}

#[test]
fn split_names_old_parts_and_deletes_nothing() {
    let place = Workplace::new(&[("c.yml", "l:\n  - a\n  - b\n  - c\n"), ("own/notes.txt", "x\n")]);
    let split = ["split", "c.yml", "--at", "l", "-o", "own"];
    let ran = place.run(&split);
    ran.expect(0, "", &["created own/item-3.yml"]);
    assert!(!ran.messages.contains("note:"), "{}", ran.messages);
    place.write("c.yml", "l:\n  - a\n  - c\n");
    let one =
        "note: own/item-3.yml has no entry in c.yml. If it is an old part, remove it, because combine takes it too\n";
    let split = [&split[..], &["--force"]].concat();
    place.run(&[&split[..], &["--dry-run"]].concat()).says(0, &[one]);
    place.run(&split).expect(0, "", &[one, "changed own/item-2.yml"]);
    place
        .run_with("l: [a]\n", &["split", "-", "--at", "l", "-o", "own"])
        .expect(
            0,
            "",
            &["own/item-2.yml, own/item-3.yml have no entry in standard input"],
        );
    assert_eq!(place.read("own/item-3.yml"), "c\n");
    // one part alone says nothing about the others, and files beside the source are no parts
    for quiet in [
        &["split", "c.yml", "--at", "l", "-o", "own", "--only", "item-1.yml"][..],
        &["split", "c.yml", "--at", "l", "-o", "."],
        &["split", "c.yml", "--at", "l"],
    ] {
        let ran = place.run(quiet);
        assert!(ran.code == 0 && !ran.messages.contains("no entry"), "{}", ran.messages);
    }
}

#[test]
fn combine_never_makes_a_file_that_no_program_can_read() {
    let place = Workplace::new(&[
        ("parts/a.yml", "1\n"),
        ("parts/k.yml", "*x\n"),
        ("old.yml", "a: 1\n"),
        ("anchor.yml", "z: &x 1\n"),
    ]);
    let before = place.all();
    for arguments in [
        ["-o", "new.yml"].as_slice(),
        &["-o", "new.yml", "--dry-run"],
        &["-o", "new.yml", "--documents"],
        &["-o", "old.yml", "--extend"],
        &["--stdout"],
        &["--into", "old.yml"],
    ] {
        place.run(&[&["combine", "parts"], arguments].concat()).expect(
            2,
            "",
            &[
                "k.yml",
                "the alias \"*x\" has no anchor before it",
                "put the text in quotes if the * belongs to it",
            ],
        );
    }
    assert_eq!(place.all(), before);
    place
        .run(&["combine", "parts", "-o", "anchor.yml", "--extend", "--short-keys"])
        .expect(0, "", &["changed anchor.yml"]);
    assert_eq!(place.read("anchor.yml"), "z: &x 1\na: 1\nk: *x\n");
}

/// The mistake was there before, so it is still possible to work with the file.
#[test]
fn split_keeps_an_old_alias_without_an_anchor() {
    let place = Workplace::new(&[("a.yml", "a: *x\nb: 1\n")]);
    place
        .run(&["split", "a.yml", "--stdout"])
        .expect(0, "# a.yml\n*x\n---\n# b.yml\n1\n", &[]);
    place.run(&["split", "a.yml", "-o", "parts"]).expect(0, "", &[]);
    place.write("parts/b.yml", "2\n");
    place.run(&["combine", "parts", "--into", "a.yml"]).expect(0, "", &[]);
    assert_eq!(place.read("a.yml"), "a: *x\nb: 2\n");
}

#[test]
fn combine_with_one_input_says_how_to_name_the_output() {
    let place = Workplace::new(&[("k8s/a.yml", "a: 1\n")]);
    place.run(&["combine", "k8s", "all.yml", "--short-keys"]).expect(
        2,
        "",
        &["did you mean confq combine k8s -o all.yml --short-keys"],
    );
    place
        .run(&["combine", "k8s", "--stdout", "--dry-run"])
        .expect(2, "", &["here none is written"]);
    assert_eq!(place.names(), ["k8s/", "k8s/a.yml"]);
}

#[test]
fn the_key_of_a_text_is_the_name_of_its_file() {
    let all = "Dockerfile:\n  __RAW: |\n    FROM alpine\nMakefile: {__IMPORT: base.mk}\napp.yml:\n  a: 1\n";
    let place = Workplace::new(&[("all.yml", all), ("base.mk", "a:\n")]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(
        0,
        "",
        &["created out/Dockerfile\ncreated out/Makefile\ncreated out/app.yml\n"],
    );
    place
        .run(&["combine", "out", "--into", "all.yml"])
        .expect(0, "", &["all.yml stays as it is"]);
    place.run(&["combine", "out", "-o", "new.yml"]).expect(0, "", &[]);
    assert!(
        place
            .read("new.yml")
            .starts_with("Dockerfile:\n  __RAW: |\n    FROM alpine\nMakefile:\n")
    );
}

/// Hidden jobs of GitLab have such keys.
#[test]
fn a_map_below_a_key_with_a_dot_is_a_yaml_file() {
    let jobs = ".base:\n  image: a\nunit:\n  script: [make]\n.env:\n  __RAW: |\n    A=1\n";
    let place = Workplace::new(&[("jobs.yml", jobs)]);
    place.run(&["split", "jobs.yml", "-o", "jobs"]).expect(
        0,
        "",
        &["created jobs/.base.yml\ncreated jobs/unit.yml\ncreated jobs/.env\n"],
    );
    place
        .run(&["check", "jobs.yml", "jobs"])
        .expect(0, "", &["jobs.yml fits, 3 parts checked"]);
    place
        .run(&["combine", "jobs", "--into", "jobs.yml"])
        .expect(0, "", &["jobs.yml stays as it is"]);
    place.run(&["combine", "jobs", "--stdout", "--short-keys"]).expect(
        0,
        ".base:\n  image: a\n.env:\n  __RAW: |\n    A=1\nunit:\n  script: [make]\n",
        &[],
    );
    place.write("jobs/.other.yml", "image: b\n");
    place
        .run(&["combine", "jobs", "--into", "jobs.yml"])
        .expect(0, "", &["from jobs/.other.yml"]);
    assert_eq!(place.read("jobs.yml"), format!("{jobs}.other:\n  image: b\n"));
}

#[test]
fn a_short_key_never_meets_the_key_of_a_text() {
    let place = Workplace::new(&[("two/Dockerfile", "x\n"), ("two/Dockerfile.yml", "a: 1\n")]);
    place.run(&["combine", "two", "--stdout", "--short-keys"]).expect(
        0,
        "Dockerfile:\n  __RAW: |\n    x\nDockerfile.yml:\n  a: 1\n",
        &[],
    );
}

#[test]
fn broken_parts_are_named_as_they_can_be_opened() {
    let place = Workplace::new(&[
        ("all.yml", "a: 1\nb: 2\n"),
        ("parts/a.yml", "x: y: z\n"),
        ("parts/b.yml", "2\n"),
    ]);
    let before = place.all();
    for arguments in [
        vec!["combine", "parts", "--into", "all.yml"],
        vec!["combine", "parts", "--stdout"],
        vec!["check", "all.yml", "parts"],
    ] {
        place.run(&arguments).expect(2, "", &["parts/a.yml:1: "]);
    }
    assert_eq!(place.all(), before);
}

#[cfg(unix)]
#[test]
fn nothing_outside_is_read_or_written() {
    let place = Workplace::new(&[
        ("in/all.yml", "a.txt: {__IMPORT: link.txt}\n"),
        ("secret.txt", "secret"),
        ("parts/b.yml", "1\n"),
        ("in/up.yml", "../a.yml: 1\n"),
        ("b.yml", "a: 1\n"),
        ("outside.yml", "s: 1\n"),
    ]);
    std::os::unix::fs::symlink("../secret.txt", place.path("in/link.txt")).unwrap();
    std::os::unix::fs::symlink("../outside.yml", place.path("parts/a.yml")).unwrap();
    place.run(&["split", "in/all.yml", "-o", "out"]).expect(
        2,
        "",
        &["link.txt", "use --allow-outside if this is right"],
    );
    place
        .run(&["split", "in/up.yml", "-o", "out", "--force"])
        .expect(2, "", &["leads out of the target folder"]);
    place.run(&["check", "b.yml", "parts"]).expect(
        2,
        "",
        &["parts/a.yml is a link that leads out of the folder parts"],
    );
    place
        .run(&["set", "parts", "s", "2"])
        .expect(2, "", &["parts/a.yml is a symbolic link and is left out"]);
    place
        .run(&["set", "parts/*.yml", "s", "2"])
        .expect(2, "", &["parts/a.yml is a symbolic link and is left out"]);
    assert_eq!(place.read("outside.yml"), "s: 1\n");
    assert!(!place.path("out").exists());
    place
        .run(&["split", "in/all.yml", "-o", "out", "--allow-outside"])
        .expect(0, "", &[]);
    assert_eq!(place.read("out/a.txt"), "secret");
}

/// Others can often read the log of a build server.
#[test]
fn without_values_only_the_paths_are_shown() {
    let old = "a: hunter2\nb: [hunter2, x]\ngone: hunter2\nm: {k: hunter2}\n";
    let new = "a: hunter3\nb: [x, hunter2]\nm: {k: 'hunter3', l: hunter2}\nnew: hunter2\n";
    let place = Workplace::new(&[
        ("old.yml", old),
        ("new.yml", new),
        ("broken.yml", "a: \"hunter2\n"),
        ("parts/a.yml", "hunter3\n"),
        ("parts/b.yml", "[x, hunter2]\n"),
        ("parts/gone.yml", "hunter2\n"),
        ("parts/m.yml", "{k: hunter3}\n"),
    ]);
    let lines = "~ a\n> b[0] is now at [1]\n- gone\n~ m.k\n+ m.l\n+ new\n";
    place
        .run(&["diff", "old.yml", "new.yml", "--no-values"])
        .expect(1, lines, &[]);
    let lines = "parts/a.yml: ~ the whole document\nparts/b.yml: > [0] is now at [1]\nparts/m.yml: ~ k\n";
    let ran = place.run(&["check", "old.yml", "parts", "--no-values"]);
    ran.expect(1, lines, &["3 of 4 parts are missing or different"]);
    let hash = "1".repeat(40);
    for file in ["new.yml", "broken.yml"] {
        let git = [
            "diff",
            "--no-values",
            "--",
            "x.yml",
            "old.yml",
            &hash,
            "100644",
            file,
            &hash,
            "100644",
        ];
        let ran = place.run(&git);
        assert!(
            !(ran.output.clone() + &ran.messages).contains("hunter"),
            "{}",
            ran.output
        );
        ran.says(0, &[]);
    }
    for command in [&["diff", "old.yml", "new.yml"][..], &["check", "old.yml", "parts"]] {
        let ran = place.run(&[command, &["--no-values", "--format", "json"]].concat());
        assert!(
            ran.output.contains("\"old_line\": 1") && !ran.output.contains("hunter"),
            "{}",
            ran.output
        );
        assert!(place.run(command).output.contains("hunter"));
    }
}

#[test]
fn answers_for_programs_are_json() {
    let place = Workplace::new(&[
        ("old.yml", "a: 1\nb: [1, 2]\ngone: \"x\"\n"),
        ("new.yml", "a: 2\nb: [1, 2]\nnew: y\n"),
        ("parts/a.yml", "5\n"),
        ("parts/c.yml", "1\n"),
    ]);
    place.run(&["diff", "old.yml", "new.yml", "--format", "json"]).expect(
        1,
        "{\n  \"complete\": true,\n  \"differences\": [\n    {\"change\": \"changed\", \"path\": \"a\", \"old\": \"1\", \"old_line\": 1, \
         \"new\": \"2\", \"new_line\": 1},\n    {\"change\": \"removed\", \"path\": \"gone\", \"old\": \"x\", \"old_line\": 3},\n    \
         {\"change\": \"added\", \"path\": \"new\", \"new\": \"y\", \"new_line\": 3}\n  ]\n}\n",
        &[],
    );
    place.run(&["diff", "old.yml", "old.yml", "--format=json"]).expect(
        0,
        "{\n  \"complete\": true,\n  \"differences\": []\n}\n",
        &["no difference"],
    );
    place.run(&["diff", "old.yml", "new.yml", "--format", "xml"]).expect(
        2,
        "",
        &["--format is text or json, not \"xml\""],
    );
    place.run(&["check", "new.yml", "parts", "--format", "json"]).expect(
        1,
        "{\n  \"fits\": false,\n  \"parts\": 3,\n  \"problems\": [\n    {\n      \"file\": \"parts/a.yml\",\n      \"problem\": \"different\",\n      \
         \"differences\": [\n        {\"change\": \"changed\", \"path\": \"\", \"old\": \"2\", \"old_line\": 1, \"new\": \"5\", \"new_line\": 1}\n      ]\n    },\n    \
         {\n      \"file\": \"parts/b.yml\",\n      \"problem\": \"missing\"\n    },\n    {\n      \"file\": \"parts/new.yml\",\n      \"problem\": \"missing\"\n    },\n    \
         {\n      \"file\": \"parts/c.yml\",\n      \"problem\": \"new\"\n    }\n  ]\n}\n",
        &[],
    );
    let place_with_broken = Workplace::new(&[
        ("all.yml", "a: 1\nb: 2\n"),
        ("parts/a.yml", "x: [\n"),
        ("parts/b.yml", "2\n"),
    ]);
    place_with_broken
        .run(&["check", "all.yml", "parts", "--format", "json"])
        .expect(
            2,
            "{\n  \"fits\": false,\n  \"parts\": 2,\n  \"problems\": [\n    {\n      \"file\": \"parts/a.yml\",\n      \
         \"problem\": \"unreadable\"\n    }\n  ]\n}\n",
            &["error: parts/a.yml:1: the [ that opens here is never closed"],
        );
    place.run(&["split", "new.yml", "-o", "parts", "--only", "a", "b", "--force", "-n", "--format", "json"]).expect(
        0,
        "{\n  \"files\": [\n    {\n      \"file\": \"parts/a.yml\",\n      \"action\": \"overwrite\",\n      \"document\": 1,\n      \"path\": \"a\",\n      \
         \"line\": 1\n    },\n    {\n      \"file\": \"parts/b.yml\",\n      \"action\": \"create\",\n      \"document\": 1,\n      \"path\": \"b\",\n      \"line\": 2\n    }\n  ]\n}\n",
        &[],
    );
    place.run(&["split", "new.yml", "--format", "json"]).expect(
        2,
        "{\n  \"errors\": [\n    {\"message\": \"--format needs --dry-run\", \"code\": null, \"tips\": [], \"command\": null}\n  ]\n}\n",
        &["--format needs --dry-run"],
    );
}

#[test]
fn lint_names_each_file_once_and_goes_on_after_a_missing_one() {
    let place = Workplace::new(&[
        ("conf/traps.yml", "a: no\n"),
        ("conf/fine.yaml", "a: 1\n"),
        ("conf/note.txt", "a: no\n"),
        ("chart.yaml", "{{ if x }}\na: 1\n{{ end }}\n"),
    ]);
    let finding = place.run(&["lint", "conf"]);
    finding.says(1, &["1 finding in 1 of 2 files"]);
    assert!(finding.output.starts_with("conf/traps.yml:1:4: ") && finding.output.ends_with(" (boolean-word)\n"));
    place.run(&["lint", "conf/*.yml", "conf", "nothing.yml"]).expect(
        2,
        &finding.output,
        &["there is no file nothing.yml"],
    );
    place.run(&["lint", "chart.yaml"]).expect(
        0,
        "",
        &[
            "chart.yaml: template, not everything is checked (line 2",
            "no findings in 0 files",
        ],
    );
    place
        .run(&["lint", "conf", "--ignore", "lost-zero,boolean-word"])
        .expect(0, "", &["no findings in 2 files"]);
    place
        .run(&["lint", "conf", "--ignore", "boolean"])
        .expect(2, "", &["--ignore: there is no rule \"boolean\""]);
    place.run(&["lint", "conf", "--format", "xml"]).expect(
        2,
        "",
        &["--format is text, json, github, gitlab or sarif, not \"xml\""],
    );
    let sarif = place.run(&["lint", "conf", "--format", "sarif"]).output;
    let schema = "\"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\"";
    assert!(sarif.contains(schema), "{sarif}");
    place.write("typo.yml", "a: no # confq: ignore boolen-word\n");
    place
        .run(&["lint", "typo.yml"])
        .expect(2, "", &["typo.yml: line 1: there is no rule \"boolen-word\""]);
}

#[test]
fn lint_leaves_out_what_is_excluded() {
    let place = Workplace::new(&[
        ("a.yml", "a: 1\n"),
        ("vendor/x/b.yml", "a: no\n"),
        ("libs/vendor/c.yml", "a: no\n"),
        ("charts/d.yml", "a: no\n"),
    ]);
    for excluded in [
        "vendor, charts",
        " charts ,vendor",
        "**/vendor/**, charts",
        "**/vendor,**/d.yml",
    ] {
        for word in [".", "**/*.yml"] {
            place
                .run(&["lint", "--exclude", excluded, word])
                .expect(0, "", &["no findings in 1 file"]);
        }
    }
    place
        .run(&[
            "lint",
            "--exclude",
            "vendor",
            "a.yml",
            "vendor/*/*.yml",
            "vendor/gone.yml",
        ])
        .expect(0, "", &["no findings in 1 file"]);
    place
        .run(&["lint", "--exclude", "vendor", "a.yml", "charts/*.yaml"])
        .expect(2, "", &["no file matches the pattern charts/*.yaml"]);
}

#[cfg(unix)]
#[test]
fn lint_goes_on_after_a_folder_that_cannot_be_opened() {
    use std::os::unix::fs::PermissionsExt;
    let place = Workplace::new(&[
        ("a.yml", "a: no\n"),
        ("data/closed/b.yml", "a: no\n"),
        ("z/c.yml", "a: no\n"),
    ]);
    let set = |mode| {
        let folder = place.path("data/closed");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set(0o000);
    // root may open everything
    let is_open = std::fs::read_dir(place.path("data/closed")).is_ok();
    let all = [".", "**/*.yml"].map(|word| place.run(&["lint", word]));
    let left_out = [".", "**/*.yml", "*/*/*.yml"].map(|word| place.run(&["lint", "--exclude", "data", "z", word]));
    set(0o755);
    if is_open {
        return;
    }
    for ran in all {
        ran.says(2, &["error: no permission to read the folder data/closed\n"]);
        assert!(
            ran.output.starts_with("a.yml:1:4:") && ran.output.contains("\nz/c.yml:1:4:"),
            "{}",
            ran.output
        );
    }
    for ran in left_out {
        ran.says(1, &[" in "]);
        assert!(!ran.messages.contains("closed"), "{}", ran.messages);
    }
}

/// The finding names the cause already, and a text that was never YAML needs no advice about colons.
#[test]
fn lint_says_each_cause_once() {
    let place = Workplace::new(&[
        ("tab.yml", "a:\n\tb: 1\n\tc: 2\n"),
        ("dash.yml", "ports:\n  -name: web\n   port: 80\n"),
        (
            "server.log.yml",
            "2026-12-20 07:00:01 [INFO] server started on port 80\n2026-12-20 07:00:02 [WARN] slow answer: 3 s\n\
             2026-12-20 07:00:03 [ERROR] gone\n",
        ),
    ]);
    let tab = place.run(&["lint", "tab.yml"]);
    let finding = "tab.yml:2:1: This is not valid YAML: a tab is used for the indentation. Use spaces, YAML does not allow tabs here. (syntax)\n";
    let repair = "tab.yml:2: possible repair: write spaces and no tab\n  - 2 | \tb: ...\n  - 3 | \tc: ...\n  + 2 |   b: ...\n  + 3 |   c: ...\n\n  \
                  With this change the file can be read. Nothing was written, confq lint tab.yml --repair writes it.\n\n1 finding in 1 file\n";
    tab.expect(1, finding, &[]);
    assert_eq!(tab.messages, repair);
    let log = place.run(&["lint", "server.log.yml"]);
    let finding = "server.log.yml:1:1: This is not YAML, it looks like a log or the output of a program. Check the name of the file, or \
                   leave it out. (syntax)\n";
    log.expect(1, finding, &[]);
    assert_eq!(log.messages, "1 finding in 1 file\n");
    // the finding names another line, so here the cause is new
    let dash = place.run(&["lint", "dash.yml"]);
    assert!(dash.output.starts_with("dash.yml:3:"), "{}", dash.output);
    dash.says(
        1,
        &["dash.yml:2: a space is missing after the dash of \"-name: ...\"\n  possible repair: "],
    );
    assert!(!dash.messages.contains("Reading stopped"), "{}", dash.messages);
    for format in ["json", "sarif", "github"] {
        let ran = place.run(&["lint", "server.log.yml", "--format", format]);
        assert_eq!(ran.output.matches("it looks like a log").count(), 1, "{}", ran.output);
    }
}

#[test]
fn a_repair_leaves_json_and_loses_nothing() {
    let files = [
        // only YAML has a # for the line
        (
            "action.json",
            "{\n  \"a\": {{ x }},\n  \"b\": {\n    'c\": 1,\n    \"d\": 2\n  }\n}\n",
        ),
        // everything but the comment would go
        ("start.json", "\n  // one\n  /* two */\n  \"a: 1,\n}\n"),
        ("only.json", "{\n  \"a\": \"http://a.example, // one\n}\n"),
    ];
    let place = Workplace::new(&files);
    for (name, text) in files {
        let ran = place.run(&["lint", name, "--repair"]);
        ran.says(1, &["could change a comment or leave a mistake", "nothing was written"]);
        assert_eq!(place.read(name), text);
        let ran = place.run(&["lint", name]);
        assert!(!ran.messages.contains("--repair writes it"), "{}", ran.messages);
    }
    // the // of an address is no comment
    let place = Workplace::new(&[("a.json", "{\n  \"a\": \"http://a.example\n}\n")]);
    place.run(&["lint", "a.json", "--repair"]).says(0, &["changed a.json"]);
    assert_eq!(place.read("a.json"), "{\n  \"a\": \"http://a.example\"\n}\n");
}

#[test]
fn lint_writes_a_repair_only_if_somebody_asks() {
    const BROKEN: &str = "# routes\nto:mail\nnote: \"staff\nport: 010 # old\n";
    const CONFLICT: &str = "a:\n<<<<<<< HEAD\n  b: 1\n=======\n  b: 2\n>>>>>>> main\n";
    let place = Workplace::new(&[
        ("a.yml", BROKEN),
        ("comma.json", "{\n  b\": \"{{ x }}\",\n  \"c\" \"d\"\n}\n"),
        ("comment.json", "{\n  \"a\": \"x, // two\n  \"b\": 1 // three\n}\n"),
        ("b.json", "{\n  \"a\": 1 // one\n  \"b\": 2\n}\n"),
        ("conflict.yml", CONFLICT),
        ("no.yml", "a: [{]}\n  b: ?x\n c\n- d: ]\n"),
    ]);
    let before = place.all();
    let command = "Nothing was written, confq lint a.yml --repair writes it.\n";
    place.run(&["lint", "a.yml"]).says(1, &[command]);
    place.run(&["get", "a.yml", "port"]).expect(2, "", &[command]);
    place.run(&["lint", "a.yml", "--repair", "-n"]).says(1, &[command]);
    let fix = place.run(&["lint", "a.yml", "--fix"]);
    fix.expect(2, "", &["tip: did you mean confq lint a.yml --repair"]);
    for files in [vec!["."], vec!["*.yml"], vec!["-"], vec!["a.yml", "b.json"]] {
        let ran = place.run(&[&["lint", "--repair"], files.as_slice()].concat());
        ran.expect(2, "", &["--repair is for one file"]);
    }
    for (name, reason) in [
        ("conflict.yml", "one side of a merge conflict"),
        ("no.yml", "no repair is known"),
        // with the comma, only YAML could read it
        ("comma.json", "could change a comment or leave a mistake"),
        ("comment.json", "could change a comment or leave a mistake"),
    ] {
        place
            .run(&["lint", name, "--repair"])
            .says(1, &[reason, "nothing was written"]);
        let ran = place.run(&["lint", name]);
        assert!(!ran.messages.contains("--repair writes it"), "{}", ran.messages);
    }
    let still = "After this change the file still has a mistake. Nothing was written.\n";
    place.run(&["lint", "comma.json"]).says(1, &[still]);
    assert_eq!(place.all(), before);
    let ran = place.run(&["lint", "a.yml", "--repair"]);
    ran.says(
        1,
        &[
            "  - 2 | to:...\n",
            "  + 2 | to: ...\n",
            "A repair is a guess",
            "changed a.yml (2 lines changed",
        ],
    );
    // the zero is a finding of the repaired file
    assert!(
        ran.output.starts_with("a.yml:4:7:") && ran.output.lines().count() == 1,
        "{}",
        ran.output
    );
    let repaired = "# routes\nto: mail\nnote: \"staff\"\nport: 010 # old\n";
    assert_eq!(place.read("a.yml"), repaired);
    let json = place.run(&["lint", "b.json", "--repair", "--format", "json"]);
    json.expect(0, "[]\n", &["changed b.json (1 line changed"]);
    assert_eq!(place.read("b.json"), "{\n  \"a\": 1, // one\n  \"b\": 2\n}\n");
    let again = place.run(&["lint", "b.json", "--repair"]);
    again.expect(0, "", &["b.json can be read, so there is nothing to repair"]);
}

#[test]
fn lint_says_in_a_note_that_a_list_is_one_text() {
    let place = Workplace::new(&[("a.yml", "ports:\n  -\"443:443\"\n  -\"80:80\"\n"), ("b.yml", "b: 1\n")]);
    let ran = place.run(&["lint", "a.yml", "b.yml"]);
    ran.expect(0, "", &[]);
    let note =
        "note: a.yml: line 2: a space is missing after the dash of \"-\"...\"\", so this is a text and not a list\n";
    assert_eq!(ran.messages, format!("{note}no findings in 2 files\n"));
    place
        .run(&["lint", "a.yml", "--format", "json"])
        .expect(0, "[]\n", &[note]);
}

/// Git calls the program with seven words, and stops if the exit code is not 0.
#[cfg(unix)]
#[test]
fn git_shows_differences_in_meaning() {
    use std::process::Command;
    let place = Workplace::new(&[
        (".gitattributes", "*.yml diff=confq\n*.toml diff=confq\n"),
        ("a.yml", "a: 1\nb: 2\n"),
        ("b.yml", "x: 1\n"),
        ("-h.yml", "x: 1\n"),
        ("--.yml", "x: 1\n"),
    ]);
    let git = |arguments: &[&str]| {
        let run = Command::new("git")
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args([
                "-c",
                &format!("diff.confq.command='{}' diff --", env!("CARGO_BIN_EXE_confq")),
            ])
            .args(arguments)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_PAGER", "cat")
            .current_dir(place.path(""))
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    place.write("a.yml", "b: 2 # two\na: 5\n");
    place.write("b.yml", "\"x\": 1\n");
    for name in ["-h.yml", "--.yml"] {
        place.write(name, "x: 2\n");
    }
    assert_eq!(
        git(&["diff"]),
        "confq diff --.yml\n~ x: 1 -> 2\nconfq diff -h.yml\n~ x: 1 -> 2\nconfq diff a.yml\n~ a: 1 -> 5\nconfq diff b.yml\n  only the layout or comments are different\n"
    );
    git(&["commit", "-qam", "second"]);
    place.write("a.yml", "{{ if .x }}\na: 6\n{{ end }}\n");
    git(&["add", "."]);
    place.write("a.yml", "{{ if .x }}\na: 7\n{{ end }}\n");
    place.write("b.yml", "\"x\": [\n");
    assert_eq!(
        git(&["diff"]),
        "confq diff a.yml\n--- a.yml\n+++ a.yml (changed)\n@@ -1,3 +1,3 @@\n {{ if .x }}\n-a: 6\n+a: 7\n {{ end }}\n\
         confq diff b.yml\n--- b.yml\n+++ b.yml (changed)\n@@ -1,1 +1,1 @@\n-\"x\": 1\n+\"x\": [\n"
    );
    git(&["reset", "-q", "--hard"]);
    let comment = "# the same long line in both files, so that git sees a new name\n";
    place.write("b.yml", &format!("{comment}x: 1\n"));
    git(&["commit", "-qam", "third"]);
    git(&["mv", "b.yml", "b.toml"]);
    place.write("b.toml", &format!("{comment}x = 2\n"));
    git(&["add", "."]);
    assert_eq!(git(&["diff", "--cached", "-M"]), "confq diff b.yml\n~ x: 1 -> 2\n");
}

/// The log of a build server is public.
#[test]
fn a_page_in_git_shows_no_value_that_is_to_be_hidden() {
    let page = |token: &str| format!("---\ntitle: a\ntoken: {token}\n---\n# Page\n\nWords: of: a page\n");
    let place = Workplace::new(&[
        ("old.md", &page("hunter2")),
        ("new.md", &page("hunter3")),
        ("old.env", "PASSWORD=hunter2\n"),
        ("new.env", "PASSWORD=hunter3\n"),
    ]);
    let hash = "0123456789012345678901234567890123456789";
    let run = |flags: &[&str], name, old, new, new_name| {
        let words = [name, old, hash, "100644", new, hash, "100644"];
        let words = [&["diff"], flags, &words, new_name].concat();
        place.run(&words)
    };
    let shown = run(&[], "a.md", "old.md", "new.md", &[]);
    shown.says(0, &[]);
    assert!(
        shown.output.contains("-token: hunter2\n+token: hunter3\n"),
        "{}",
        shown.output
    );
    for ran in [
        run(&["--no-values"], "a.md", "old.md", "new.md", &[]),
        run(
            &[],
            ".env",
            "old.env",
            "new.env",
            &["notes.md", "similarity index 90%\n"],
        ),
    ] {
        ran.says(0, &[]);
        assert!(ran.output.ends_with("\n  the text is different\n"), "{}", ran.output);
        assert!(!(ran.output + &ran.messages).contains("hunter"));
    }
}

/// The name of the temporary file would lead nowhere, because git removes it.
#[test]
fn a_message_for_git_names_the_real_file() {
    let place = Workplace::new(&[("a.yml", "x: 1\n"), ("temporary_a.yml", "x: [\n")]);
    std::fs::write(place.path("odd_a.yml"), b"x: \xff\n").unwrap();
    let hash = "0123456789012345678901234567890123456789";
    let run = |old| place.run(&["diff", "a.yml", old, hash, "100644", "a.yml", hash, "100644"]);
    run("temporary_a.yml").says(0, &["note: a.yml:1: the [ that opens here is never closed"]);
    run("odd_a.yml").expect(0, "confq diff a.yml\n", &["error: a.yml: this is not UTF-8 text"]);
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_part_does_not_block() {
    let place = Workplace::new(&[("all.yml", "a: 1\nb: 2\n"), ("parts/b.yml", "2\n")]);
    let made = std::process::Command::new("mkfifo")
        .arg(place.path("parts/a.yml"))
        .status()
        .unwrap();
    assert!(made.success());
    place.run(&["check", "all.yml", "parts"]).expect(
        2,
        "",
        &["parts/a.yml cannot be read: this is not a regular file"],
    );
}

#[test]
fn parts_of_an_api_go_there_and_back() {
    let api = "openapi: 3.0.0\npaths:\n  /pets:\n    get: {x: 1}\n  /pets/{id}: # one\n    get: {x: 2}\n";
    let place = Workplace::new(&[("api.yml", api), ("two.yml", "a: 1\na.yml: 2\n")]);
    place
        .run(&["split", "api.yml", "--at", "paths", "-o", "api"])
        .expect(0, "", &[]);
    place.write(
        "api/pets/{id}.yml",
        &place.read("api/pets/{id}.yml").replace("x: 2", "x: 3"),
    );
    place
        .run(&["combine", "api", "--into", "api.yml", "--at", "paths"])
        .expect(0, "", &["paths./pets/{id} (line 6)"]);
    assert_eq!(place.read("api.yml"), api.replace("x: 2", "x: 3"));
    place
        .run(&["split", "two.yml", "-o", "two"])
        .expect(2, "", &["line 1 and line 2 give the same file a.yml"]);
}

#[test]
fn an_alias_to_another_part_is_written_out_and_named() {
    let all = "base: &base {on: Off, q: \"no\"}\none: {a: *base}\ntwo:\n  - 1\n  - *base\n  - *base\n";
    let place = Workplace::new(&[("all.yml", all)]);
    let said = [
        "note: all.yml: line 2: the alias *base leads to another part, its value is written out in full\n",
        "note: all.yml: line 5: the alias *base leads to another part, its value is written out in full in 2 places\n",
    ];
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &said);
    assert_eq!(place.read("out/one.yml"), "{a: {on: Off, q: \"no\"}}\n");
    for more in [&[][..], &["--stdout"]] {
        place
            .run(&[&["split", "all.yml", "--only", "one.yml"], more].concat())
            .expect(0, "{a: {on: Off, q: \"no\"}}\n", &said[..1]);
    }
}

#[test]
fn combine_names_an_alias_that_changes_with_a_part() {
    let text = "services:\n  web: &web {port: 1}\ncopy: *web\n";
    let place = Workplace::new(&[("compose.yml", text)]);
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
        .expect(0, "", &[]);
    place.write("services/web.yml", "&web {port: 2}\n");
    place
        .run(&["combine", "services", "--into", "compose.yml", "--at", "services"])
        .expect(
            0,
            "",
            &["note: compose.yml: line 3: the alias *web gets the new value too\n"],
        );
    assert_eq!(place.read("compose.yml"), text.replace("port: 1", "port: 2"));
}

#[test]
fn a_new_part_gets_the_form_of_kyaml() {
    let text = "{\n  a: \"x\",\n  services: {},\n}\n";
    let place = Workplace::new(&[("web.yml", text), ("services/web.yml", "image: nginx\nports: [80]\n")]);
    let combine = ["combine", "services", "--into", "web.yml", "--at", "services"];
    place.run(&combine).expect(0, "", &[]);
    let web = "    web: {\n      image: \"nginx\",\n      ports: [\n        80,\n      ],\n    },\n";
    let expected = text.replace("{}", &format!("{{\n{web}  }}"));
    assert_eq!(place.read("web.yml"), expected);
    // the same parts change nothing
    place.run(&combine).expect(0, "", &[]);
    assert_eq!(place.read("web.yml"), expected);
}

#[test]
fn a_place_in_several_documents_is_not_split() {
    let place = Workplace::new(&[("two.yml", "a: 1\n---\na: 2\n"), ("parts/a.yml", "1\n")]);
    let expected = [
        "error: two.yml: the text has several documents\n",
        "tip: split it by document first",
    ];
    for arguments in [
        &["split", "two.yml", "--at", "a", "-o", "new"][..],
        &["check", "two.yml", "parts", "--at", "a"],
        &["combine", "parts", "--into", "two.yml", "--at", "a"],
    ] {
        let ran = place.run(arguments);
        ran.says(2, &expected);
        assert!(!ran.messages.contains("--document"), "{}", ran.messages);
    }
}

#[test]
fn an_empty_document_is_left_out_with_a_note() {
    let place = Workplace::new(&[("empty.yml", "a: 1\n---\n"), ("b.yml", "1\n")]);
    place.run(&["combine", "empty.yml", "b.yml", "--stdout"]).expect(
        0,
        "empty.yml:\n  a: 1\nb.yml: 1\n",
        &["an empty document of empty.yml is left out"],
    );
}

#[test]
fn exploding_aliases_and_very_long_names_are_refused_in_a_short_message() {
    let mut aliases = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for number in 1..12 {
        let below = vec![format!("*a{}", number - 1); 10].join(", ");
        aliases.push_str(&format!("a{number}: &a{number} [{below}]\n"));
    }
    let long = format!("{}: 1\nb: 1\n", "x".repeat(100_000));
    let place = Workplace::new(&[("aliases.yml", &aliases), ("long.yml", &long)]);
    place.run(&["split", "aliases.yml", "-o", "out"]).expect(
        2,
        "",
        &[
            "the aliases would become more than 10 MiB",
            "keep the anchors and their aliases in one part",
        ],
    );
    let ran = place.run(&["split", "long.yml", "-o", "out"]);
    ran.expect(2, "", &["is longer than 255 bytes", "tip: choose a shorter name"]);
    assert!(ran.messages.len() < 600, "{} bytes", ran.messages.len());
    assert!(!place.path("out").exists());
}

#[test]
fn a_new_part_is_found_by_check_and_added() {
    let place = Workplace::new(&[("compose.yml", "services:\n  web: {a: 1}\nname: x\n")]);
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
        .expect(0, "", &[]);
    place.write("services/db.yml", "image: postgres # new\n");
    place
        .run(&["check", "compose.yml", "services", "--at", "services"])
        .expect(1, "services/db.yml: the file has no entry in compose.yml\n", &[]);
    let combine = ["combine", "services", "--into", "compose.yml", "--at", "services"];
    let trial = place.run(&[&combine[..], &["--dry-run"]].concat());
    assert!(
        trial.output.contains("+  db:\n+    image: postgres # new\n"),
        "{}",
        trial.output
    );
    place.run(&combine).expect(0, "", &["services/db.yml"]);
    assert_eq!(
        place.read("compose.yml"),
        "services:\n  web: {a: 1}\n  db:\n    image: postgres # new\nname: x\n"
    );
    place
        .run(&["check", "compose.yml", "services", "--at", "services"])
        .expect(0, "", &[]);
    place
        .run(&["combine", "services", "-o", "short.yml", "--short-keys"])
        .expect(0, "", &[]);
    assert!(place.read("short.yml").contains("\nweb: ") || place.read("short.yml").starts_with("db:"));
}

#[test]
fn marks_with_a_comment_and_lists_of_objects_are_split() {
    let list = "kind: List\nitems:\n- kind: Pod\n  metadata: {name: a}\n- kind: Service\n  metadata: {name: b}\n";
    let place = Workplace::new(&[
        ("marks.yml", "--- # first\na: 1\n--- # second\nb: 1\n"),
        ("list.yml", list),
    ]);
    place.run(&["split", "marks.yml", "-o", "marks"]).expect(0, "", &[]);
    assert_eq!(place.read("marks/document-2.yml"), "# second\nb: 1\n");
    place
        .run(&["combine", "marks", "--into", "marks.yml"])
        .expect(0, "", &["stays as it is"]);
    let names = ["--at", "items", "--name", "{kind}-{name}.yml"];
    place
        .run(&[&["split", "list.yml", "-o", "list"], &names[..]].concat())
        .expect(0, "", &["created list/pod-a.yml\ncreated list/service-b.yml"]);
    place
        .run(&[&["combine", "list", "--into", "list.yml"], &names[..]].concat())
        .expect(0, "", &["stays as it is"]);
    assert_eq!(place.read("list.yml"), list);
}

#[test]
fn a_removed_folder_has_its_line_in_the_file() {
    let place = Workplace::new(&[("a.yml", "z: 1\npaths/:\n  a: 1\n  b: 2\n")]);
    place.run(&["split", "a.yml", "-o", "parts"]).expect(0, "", &[]);
    // the text before it gets longer
    place.write("parts/z.yml", "x: 1\ny: 2\nw: 3\n");
    std::fs::remove_dir_all(place.path("parts/paths")).unwrap();
    let combine = ["combine", "parts", "--into", "a.yml", "--dry-run"];
    place.run(&combine).expect(
        2,
        "",
        &["tip: confq combine parts --into a.yml --dry-run --delete shows what would go\n"],
    );
    place.run(&[&combine[..], &["--delete"]].concat()).says(
        0,
        &[
            "removed: paths/.b (line 4), because parts/paths/b.yml is gone\n",
            "removed: paths/ (line 2), because parts/paths/ is gone\n",
        ],
    );
}

/// The first repair is only the most likely one.
#[test]
fn the_second_possible_repair_can_be_written_too() {
    const TEXT: &str = "prices:\n  small: 4\n large: 9\nnote: x\n";
    let place = Workplace::new(&[("p.yml", TEXT)]);
    place.run(&["lint", "p.yml"]).says(
        1,
        &[
            "confq lint p.yml --repair writes it.\n",
            "Another possible repair",
            ", confq lint p.yml --repair=2 writes it\n",
        ],
    );
    for (flag, expected) in [
        ("--repair", "  large"),
        ("--repair=1", "  large"),
        ("--repair=2", "large"),
    ] {
        for arguments in [["lint", "p.yml", flag], ["lint", flag, "p.yml"]] {
            place.write("p.yml", TEXT);
            let ran = place.run(&arguments);
            ran.says(0, &["A repair is a guess", "changed p.yml (1 line changed"]);
            assert!(!ran.messages.contains("writes it"), "{}", ran.messages);
            assert_eq!(place.read("p.yml"), TEXT.replace(" large", expected), "{flag}");
        }
    }
    place.write("p.yml", TEXT);
    for (flag, words) in [
        ("--repair=9", "possible repairs known, nothing was written"),
        ("--repair=0", "--repair=0 is no number of a repair"),
        ("--repair=x", "--repair=x is no number of a repair"),
    ] {
        place.run(&["lint", "p.yml", flag]).expect(2, "", &[words]);
    }
    assert_eq!(place.read("p.yml"), TEXT);
}

#[test]
fn a_tip_names_a_line_that_is_there() {
    let place = Workplace::new(&[("a.yml", "a: 1\nb: 2\n"), ("long.yml", &"# x\n".repeat(20))]);
    place.run(&["get", "a.yml"]).says(2, &["such as a.yml:2\n"]);
    place.run(&["get", "long.yml"]).says(2, &["such as long.yml:14\n"]);
}

#[test]
fn a_mistyped_name_gets_the_file_of_the_same_language() {
    let files = [
        ("Cargo.toml", "a = 1\n"),
        ("app.ini", "a = 1\n"),
        ("prod.env", "A=1\n"),
        ("main.tf", "a = 1\n"),
        ("notes.txt", "a\n"),
    ];
    let place = Workplace::new(&files);
    let names = [
        ("Crago.toml", "Cargo.toml"),
        ("ap.ini", "app.ini"),
        ("prd.env", "prod.env"),
        ("mian.tf", "main.tf"),
        ("prod.evn", "prod.env"),
        ("app.nii", "app.ini"),
    ];
    for (wrong, right) in names {
        let tip = format!("did you mean confq get {right} a\n");
        place
            .run(&["get", wrong, "a"])
            .says(2, &[&format!("there is no file {wrong}"), &tip]);
    }
    for wrong in [".npmrc", "note.toml", ".envrc.toml"] {
        place
            .run(&["get", wrong, "a"])
            .says(2, &["tip: check the name and the folder you are in"]);
    }
}

#[test]
fn a_note_says_if_a_file_is_generated() {
    const SIGN: &str = "# Code generated by hunter2. DO NOT EDIT.\n";
    let generated = format!("{SIGN}a: 1\nb: 2\n");
    let place = Workplace::new(&[
        ("k/a.yml", &generated),
        ("k/b.yml", &generated),
        ("k/c.yml", "a: 1 # do not edit\nb: 2\n"),
        ("a.toml", "# @generated\na = 1\n"),
    ]);
    let note = "the comment at the top says that this file is generated or not to be edited, so the change can be lost";
    for arguments in [
        &["set", "k/a.yml", "a", "3"][..],
        &["rename", "k/a.yml", "b", "c"],
        &["delete", "k/a.yml", "c", "--dry-run"],
        &["delete", "k/a.yml", "c"],
        &["set", "a.toml", "a", "2"],
    ] {
        let ran = place.run(arguments);
        ran.says(0, &[&format!("{}: {note}\n", arguments[1])]);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    assert_eq!(place.read("k/a.yml"), format!("{SIGN}a: 3\n"));
    let many = place.run(&["set", "k", "a", "4"]);
    many.says(
        0,
        &["note: k/a.yml, k/b.yml say at the top that they are generated or not to be edited"],
    );
    // nothing is lost where nothing changes, or where the text comes through a pipe
    for ran in [
        place.run(&["set", "k", "a", "4"]),
        place.run(&["set", "k/a.yml", "a", "4"]),
        place.run(&["set", "k/c.yml", "a", "5"]),
        place.run_with(&generated, &["set", "-", "a", "3"]),
    ] {
        assert!(ran.code == 0 && !ran.messages.contains("generated"), "{}", ran.messages);
    }
}
