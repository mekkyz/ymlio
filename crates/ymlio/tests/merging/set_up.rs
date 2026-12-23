//! `ymlio merge --install` and `--uninstall`: what changes, and that everything goes back.

use super::Place;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ATTRIBUTES: &str = "*.yml merge=ymlio\n*.yaml merge=ymlio\n";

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

/// Every file at home, without the one that ymlio keeps for itself, and the settings of the repository.
fn everything(place: &Place) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut open = vec![place.0.home()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("ymlio/key") {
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
            ran.says(0, &["git now merges *.yml and *.yaml with ymlio in", "takes it back"]);
            assert_eq!(ran.output, trial.output);
            for line in [
                "+ *.yml merge=ymlio\n",
                "+ [merge \"ymlio\"]\n",
                "+     driver = if ",
                "+     recursive = text\n",
            ] {
                assert!(ran.output.contains(line), "{line} is not in {}", ran.output);
            }
            assert_eq!(
                (driver_of(&place, "a/b.yml"), driver_of(&place, "b.yaml")),
                ("ymlio".into(), "ymlio".into())
            );
            let after = everything(&place);
            run(&["--install"]).expect(0, "", &["git already merges *.yml and *.yaml"]);
            assert_eq!(everything(&place), after);
            run(&["--uninstall"]).says(0, &["git merges YAML files in", "alone again"]);
            // the two lines do nothing alone, and another repository can need them
            place.0.run(&["merge", "--uninstall", "--global"]).says(0, &[]);
            assert_eq!(everything(&place), before, "{flag} {rules:?}");
            run(&["--uninstall"]).expect(0, "", &["ymlio is not set up", "nothing was changed"]);
        }
    }
}

#[test]
fn a_repository_can_go_back_and_the_others_keep_it() {
    let place = repository(&[]);
    place.0.run(&["merge", "--install"]).says(0, &[]);
    place.0.run(&["merge", "--uninstall"]).says(0, &[]);
    let attributes = place.0.home().join(".config/git/attributes");
    assert_eq!(fs::read_to_string(&attributes).unwrap(), ATTRIBUTES);
    place.0.run(&["merge", "--install", "--global"]).says(0, &[]);
    place.0.run(&["merge", "--install"]).says(0, &[]);
    let told = "git still uses ymlio here, because it is set up for all of your repositories";
    place.0.run(&["merge", "--uninstall"]).says(0, &[told]);
}

#[test]
fn every_other_rule_wins() {
    let place = repository(&[
        (".gitattributes", "*.yaml merge=union\n"),
        ("special/.gitattributes", "*.yml -merge\n"),
    ]);
    write_at_home(&place, ".config/git/attributes", "mine.yml merge=binary\n");
    let told = "another rule for *.yaml wins here, so git does not use ymlio for these files";
    let ran = place.0.run(&["merge", "--install"]);
    ran.says(0, &[told]);
    assert!(!ran.messages.contains("rule for *.yml"));
    for (name, driver) in [
        ("a.yml", "ymlio"),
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
    for (settings, own, flag, message) in [
        (
            "[merge]\n\tdefault = other\n",
            "",
            "--global",
            "the setting merge.default is other",
        ),
        (
            "",
            "[merge]\n\tdefault = other\n",
            "--install",
            "the setting merge.default is other",
        ),
        (
            "",
            "[core]\n\tattributesFile = /x\n",
            "--install",
            "this repository has its own setting core.attributesFile",
        ),
        (
            "[core]\n\tattributesFile =\n",
            "",
            "--install",
            "the setting core.attributesFile is empty",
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
        ran.expect(2, "", &[message, "nothing was changed"]);
        assert_eq!(everything(&place), before, "{message}");
    }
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
    assert_eq!(driver_of(&place, "a.yml"), "ymlio");
}

#[test]
fn another_version_in_path_is_refused() {
    let mut place = repository(&[]);
    let before = everything(&place);
    let own = Path::new(env!("CARGO_BIN_EXE_ymlio")).parent().unwrap();
    let search = std::env::var_os("PATH").unwrap();
    let folders = std::env::split_paths(&search).filter(|other| other != own && !other.join("ymlio").exists());
    let folders: Vec<_> = folders.collect();
    let without = std::env::join_paths(&folders).unwrap();
    place.0.set("PATH", without.to_str().unwrap());
    let ran = place.0.run(&["merge", "--install"]);
    ran.expect(
        2,
        "",
        &[
            "git cannot start ymlio, because it is not in PATH, nothing was changed",
            "into PATH",
        ],
    );
    assert_eq!(everything(&place), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let program = place.0.path("old/ymlio");
        place.0.write("old/ymlio", "#!/bin/sh\necho ymlio version 0.0.1\n");
        fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        let old = [program.parent().unwrap().to_path_buf()];
        let search = std::env::join_paths(old.iter().chain(&folders)).unwrap();
        place.0.set("PATH", search.to_str().unwrap());
        let ran = place.0.run(&["merge", "--install"]);
        ran.expect(2, "", &["git starts another ymlio than this one"]);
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
