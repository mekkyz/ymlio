//! `confq merge --install` and `--uninstall`: what changes, and that everything goes back.

use super::Place;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ATTRIBUTES: &str = "*.yml merge=confq\n*.yaml merge=confq\n";

fn repository(files: &[(&str, &str)]) -> Place {
    let place = Place::new(files);
    place.git(&["init", "-q", "-b", "main"]).says(0, &[]);
    place
}

fn write_at_home(place: &Place, name: &str, content: &str) {
    let file = place.0.home().join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

/// Every file at home, without the one that confq keeps for itself, and the settings of the repository.
fn everything(place: &Place) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut open = vec![place.0.home()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("confq/key") {
                continue;
            }
            if path.is_dir() {
                open.push(path);
            } else {
                let kind = if path.is_symlink() { "link " } else { "" };
                found.insert(format!("{kind}{}", path.display()), fs::read_to_string(&path).unwrap());
            }
        }
    }
    let settings = place.0.path(".git/config");
    found.insert("settings".into(), fs::read_to_string(settings).unwrap_or_default());
    found
}

fn driver_of(place: &Place, name: &str) -> String {
    let ran = place.git(&["check-attr", "merge", "--", name]);
    ran.output.trim_end().rsplit(' ').next().unwrap().to_string()
}

#[test]
fn it_is_set_up_and_everything_goes_back() {
    let settings = "[user]\n\tname = me\n[merge]\n\tconflictStyle = merge\n";
    let rules = "# mine\n*.lock -merge\n*.yml text\n";
    for (settings, rules) in [
        (None, None),
        (Some(settings), None),
        (Some(settings), Some(rules)),
        (None, Some("*.md diff")),
    ] {
        for flag in ["", "--global"] {
            let place = repository(&[]);
            settings.inspect(|text| write_at_home(&place, ".gitconfig", text));
            rules.inspect(|text| write_at_home(&place, ".config/git/attributes", text));
            let run = |arguments: &[&str]| {
                let flags = [flag].into_iter().filter(|flag| !flag.is_empty());
                place.0.run(
                    &["merge"]
                        .into_iter()
                        .chain(arguments.iter().copied())
                        .chain(flags)
                        .collect::<Vec<_>>(),
                )
            };
            let before = everything(&place);
            let trial = run(&["--install", "--dry-run"]);
            trial.says(0, &["nothing was changed, this only shows it"]);
            assert_eq!(everything(&place), before);
            let ran = run(&["--install"]);
            ran.says(0, &["git now merges *.yml and *.yaml with confq in", "takes it back"]);
            assert_eq!(ran.output, trial.output);
            for line in [
                "+ *.yml merge=confq\n",
                "+ [merge \"confq\"]\n",
                "+     driver = \"if ",
                "+     recursive = text\n",
            ] {
                assert!(ran.output.contains(line), "{line} is not in {}", ran.output);
            }
            assert_eq!(
                (driver_of(&place, "a/b.yml"), driver_of(&place, "b.yaml")),
                ("confq".into(), "confq".into())
            );
            let after = everything(&place);
            run(&["--install"]).expect(0, "", &["git already merges *.yml and *.yaml"]);
            assert_eq!(everything(&place), after);
            run(&["--uninstall"]).says(0, &["git merges without confq in", "again"]);
            // the lines do nothing alone, and another repository can need them
            place.0.run(&["merge", "--uninstall", "--global"]).says(0, &[]);
            assert_eq!(everything(&place), before, "{flag} {rules:?}");
            run(&["--uninstall"]).expect(0, "", &["confq is not set up", "nothing was changed"]);
        }
    }
}

#[test]
fn a_repository_can_go_back_and_the_others_keep_it() {
    let place = repository(&[]);
    place.0.run(&["merge", "--install"]).says(0, &[]);
    let attributes = place.0.home().join(".config/git/attributes");
    let told = format!(
        "note: the lines of confq in {} stay for your other repositories, 'confq merge --uninstall --global' takes them out",
        attributes.display()
    );
    for _ in 0..2 {
        place.0.run(&["merge", "--uninstall"]).says(0, &[&told]);
    }
    assert_eq!(fs::read_to_string(&attributes).unwrap(), ATTRIBUTES);
    place.0.run(&["merge", "--install", "--global"]).says(0, &[]);
    place.0.run(&["merge", "--install"]).says(0, &[]);
    let told = "git still uses confq here, because it is set up for all of your repositories";
    place.0.run(&["merge", "--uninstall"]).says(0, &[told]);
}

#[test]
fn json_is_only_set_up_with_its_own_flag() {
    let place = repository(&[]);
    let names = ["a.yml", "package.json", "tsconfig.json", "a.jsonc", "package-lock.json"];
    let drivers = |place: &Place| names.map(|name| driver_of(place, name));
    place
        .0
        .run(&["merge", "--install"])
        .says(0, &["git now merges *.yml and *.yaml with"]);
    let before = everything(&place);
    let unset = "unspecified";
    assert_eq!(drivers(&place), ["confq", unset, unset, unset, unset]);

    let trial = place.0.run(&["merge", "--install", "--json", "--dry-run"]);
    assert_eq!(everything(&place), before);
    let ran = place.0.run(&["merge", "--install", "--json"]);
    ran.says(
        0,
        &["git now merges *.yml, *.yaml, *.json and *.jsonc with confq in this repository"],
    );
    assert_eq!(ran.output, trial.output);
    assert!(ran.output.contains("+ package-lock.json !merge\n") && ran.output.contains("+ [merge \"confq-json\"]\n"));
    assert!(
        !ran.output.contains("*.yml") && !ran.output.contains("[merge \"confq\"]"),
        "{}",
        ran.output
    );
    let own = "confq-json";
    assert_eq!(drivers(&place), ["confq", own, own, own, unset]);
    let after = everything(&place);
    place
        .0
        .run(&["merge", "--install", "--json"])
        .expect(0, "", &["git already merges *.yml, *.yaml, *.json"]);
    place
        .0
        .run(&["merge", "--install"])
        .expect(0, "", &["git already merges *.yml and *.yaml with"]);
    assert_eq!(everything(&place), after);

    place
        .0
        .run(&["merge", "--uninstall"])
        .says(0, &["git merges without confq in this repository again"]);
    let ran = place.0.run(&["merge", "--uninstall", "--global"]);
    assert!(ran.output.contains("- *.json merge=confq-json\n"), "{}", ran.output);
    assert_eq!(drivers(&place), [unset; 5]);
    for wrong in [
        &["merge", "--uninstall", "--json"][..],
        &["merge", "--json", "a", "b", "c"],
    ] {
        place.0.run(wrong).expect(2, "", &["--json needs --install"]);
    }
}

#[test]
fn another_rule_for_json_wins() {
    let place = repository(&[(".gitattributes", "*.json merge=union\n")]);
    let told = "another rule for *.json wins here, so git does not use confq for these files";
    let ran = place.0.run(&["merge", "--install", "--json"]);
    ran.says(0, &[told]);
    assert!(!ran.messages.contains("rule for *.jsonc") && !ran.messages.contains("rule for *.yml"));
}

#[test]
fn comments_and_other_settings_stay_in_the_file_of_git() {
    let place = repository(&[]);
    write_at_home(&place, ".gitconfig", "[user]\n\tname = me\n");
    place.0.run(&["merge", "--install", "--global"]).says(0, &[]);
    let file = place.0.home().join(".gitconfig");
    let more = "# co is for build.sh\n[alias]\n\tco = checkout\n";
    fs::write(&file, fs::read_to_string(&file).unwrap() + more).unwrap();
    place.0.run(&["merge", "--uninstall", "--global"]).says(0, &[]);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.ends_with(more), "{text}");
    assert!(!text.contains("driver") && !text.contains("recursive"), "{text}");
    // an empty section does not stop git
    place.0.write("f.yml", "a: 1\n");
    place.commit("base");
}

#[test]
fn the_shown_lines_can_be_copied() {
    let place = repository(&[]);
    let ran = place.0.run(&["merge", "--install", "--global", "--dry-run"]);
    let (_, settings) = ran.output.split_once("+ [").unwrap();
    write_at_home(&place, ".gitconfig", &format!("[{}", settings.replace("\n+ ", "\n")));
    write_at_home(&place, ".config/git/attributes", ATTRIBUTES);
    place
        .0
        .run(&["merge", "--install", "--global"])
        .expect(0, "", &["git already merges *.yml and *.yaml"]);
}

#[test]
fn a_file_that_cannot_be_written_leaves_the_other_one_as_it_was() {
    let place = repository(&[]);
    write_at_home(&place, ".config/git/attributes", "*.md diff\n");
    let lock = place.0.path(".git/config.lock");
    fs::write(&lock, "").unwrap();
    let before = everything(&place);
    let run = |flag: &str| place.0.run(&["merge", flag]);
    run("--install").expect(2, "", &["could not lock config file"]);
    assert_eq!(everything(&place), before);
    fs::remove_file(&lock).unwrap();
    run("--install").says(0, &[]);

    place.0.run(&["merge", "--install", "--global"]).says(0, &[]);
    fs::write(place.0.home().join(".gitconfig.lock"), "").unwrap();
    let before = everything(&place);
    let ran = place.0.run(&["merge", "--uninstall", "--global"]);
    ran.expect(2, "", &["could not lock config file"]);
    assert_eq!(everything(&place), before);
}

#[test]
fn every_other_rule_wins() {
    let place = repository(&[
        (".gitattributes", "*.yaml merge=union\n"),
        ("special/.gitattributes", "*.yml -merge\n"),
    ]);
    write_at_home(&place, ".config/git/attributes", "mine.yml merge=binary\n");
    let told = "another rule for *.yaml wins here, so git does not use confq for these files";
    let ran = place.0.run(&["merge", "--install"]);
    ran.says(0, &[told]);
    assert!(!ran.messages.contains("rule for *.yml"));
    for (name, driver) in [
        ("a.yml", "confq"),
        ("a.yaml", "union"),
        ("special/a.yml", "unset"),
        ("mine.yml", "binary"),
    ] {
        assert_eq!(driver_of(&place, name), driver, "{name}");
    }
    let attributes = place.0.home().join(".config/git/attributes");
    assert_eq!(
        fs::read_to_string(attributes).unwrap(),
        format!("{ATTRIBUTES}mine.yml merge=binary\n")
    );
}

#[test]
fn nothing_changes_if_git_could_not_use_it() {
    for (settings, own, flag, messages) in [
        (
            "[merge]\n\tdefault = other\n",
            "",
            "--global",
            &[
                "the setting merge.default is other",
                "git config --global --unset merge.default",
            ][..],
        ),
        (
            "",
            "[merge]\n\tdefault = other\n",
            "--install",
            &[
                "the setting merge.default is other",
                "git config --local --unset merge.default",
            ],
        ),
        (
            "",
            "[core]\n\tattributesFile = /x\n",
            "--install",
            &[
                "this repository has its own setting core.attributesFile",
                "then: confq merge --install --global",
            ],
        ),
        (
            "[core]\n\tattributesFile = .rules\n",
            "",
            "--global",
            &["the setting core.attributesFile is .rules, which is another file in each repository"],
        ),
        (
            "[core]\n\tattributesFile =\n",
            "",
            "--install",
            &["the setting core.attributesFile is empty"],
        ),
    ] {
        let place = repository(&[]);
        write_at_home(&place, ".gitconfig", settings);
        let file = place.0.path(".git/config");
        fs::write(&file, fs::read_to_string(&file).unwrap() + own).unwrap();
        let before = everything(&place);
        let ran = place.0.run(
            &["merge", "--install", flag]
                .into_iter()
                .take(if flag == "--global" { 3 } else { 2 })
                .collect::<Vec<_>>(),
        );
        ran.expect(2, "", &["nothing was changed"]);
        ran.expect(2, "", messages);
        assert_eq!(everything(&place), before, "{messages:?}");
    }
    let place = repository(&[]);
    write_at_home(&place, ".gitconfig", "[user]\n\tname = \"me\n");
    let ran = place.0.run(&["merge", "--install", "--global"]);
    ran.expect(2, "", &["git stopped: bad config line 2 in file"]);
    let place = Place::new(&[]);
    for flag in ["--install", "--uninstall"] {
        let told = "this folder is in no git repository";
        place
            .0
            .run(&["merge", flag])
            .expect(2, "", &[told, "use --global for all of yours"]);
    }
    place
        .0
        .run(&["merge", "--install", "--global"])
        .says(0, &["in all repositories of yours"]);
}

#[test]
fn another_file_for_the_attributes_is_used() {
    let place = repository(&[]);
    write_at_home(&place, ".gitconfig", "[core]\n\tattributesFile = ~/my rules\n");
    write_at_home(&place, "my rules", "\u{FEFF}*.yml text\r\n");
    place.0.run(&["merge", "--install"]).says(0, &[]);
    let rules = place.0.home().join("my rules");
    assert_eq!(
        fs::read_to_string(rules).unwrap(),
        format!("\u{FEFF}{ATTRIBUTES}*.yml text\r\n")
    );
    assert_eq!(driver_of(&place, "a.yml"), "confq");
}

#[test]
fn another_version_in_path_is_refused() {
    let mut place = repository(&[]);
    let before = everything(&place);
    let own = Path::new(env!("CARGO_BIN_EXE_confq")).parent().unwrap();
    let search = std::env::var_os("PATH").unwrap();
    let folders = std::env::split_paths(&search).filter(|other| other != own && !other.join("confq").exists());
    let folders: Vec<_> = folders.collect();
    let without = std::env::join_paths(&folders).unwrap();
    place.0.set("PATH", without.to_str().unwrap());
    let ran = place.0.run(&["merge", "--install"]);
    ran.expect(
        2,
        "",
        &[
            "git cannot start confq, because it is not in PATH, nothing was changed",
            "into PATH",
        ],
    );
    assert_eq!(everything(&place), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let program = place.0.path("old/confq");
        place.0.write("old/confq", "#!/bin/sh\necho confq version 0.0.1\n");
        fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        let old = [program.parent().unwrap().to_path_buf()];
        let search = std::env::join_paths(old.iter().chain(&folders)).unwrap();
        place.0.set("PATH", search.to_str().unwrap());
        let ran = place.0.run(&["merge", "--install"]);
        ran.expect(2, "", &["git starts another confq than this one"]);
        assert_eq!(everything(&place), before);
    }
}

#[cfg(unix)]
#[test]
fn a_linked_file_stays_a_link() {
    let place = repository(&[]);
    for (name, content) in [("gitconfig", "[user]\n\tname = me\n"), ("attributes", "*.md diff\n")] {
        write_at_home(&place, &format!("dotfiles/{name}"), content);
    }
    let home = place.0.home();
    fs::create_dir_all(home.join(".config/git")).unwrap();
    std::os::unix::fs::symlink(home.join("dotfiles/gitconfig"), home.join(".gitconfig")).unwrap();
    std::os::unix::fs::symlink(home.join("dotfiles/attributes"), home.join(".config/git/attributes")).unwrap();
    let before = everything(&place);
    place.0.run(&["merge", "--install", "--global"]).says(0, &[]);
    let shared = fs::read_to_string(home.join("dotfiles/attributes")).unwrap();
    assert_eq!(shared, format!("{ATTRIBUTES}*.md diff\n"));
    assert!(home.join(".gitconfig").is_symlink() && home.join(".config/git/attributes").is_symlink());
    place.0.run(&["merge", "--uninstall", "--global"]).says(0, &[]);
    assert_eq!(everything(&place), before);
}
