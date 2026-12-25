//! `confq merge` by hand and as a part of git. Each test has a home folder and a repository of its own.
#![expect(clippy::unwrap_used, reason = "a test that cannot go on has to stop")]
#![allow(clippy::indexing_slicing, reason = "a test may panic")]

mod by_hand;
mod cases;
mod choose;
#[expect(dead_code, reason = "the other half is for texts with one answer")]
#[path = "../../../confq-core/tests/examples_file/mod.rs"]
mod examples_file;
mod in_git;
#[path = "../../../confq-core/tests/examples_file/merges.rs"]
mod merges;
mod set_up;
#[cfg(test)]
#[path = "../workplace/mod.rs"]
mod workplace;

use std::path::Path;
use workplace::{Ran, Workplace};

/// confq cannot check a template, and the lines of `web` and `api` are alike.
const WEB: &str = "{{ x }}\nweb:\n  image: nginx\n  replicas: 1\n  memory: 1\nold:\n  replicas: 1\n";
const API: &str =
    "{{ x }}\napi:\n  image: nginx\n  replicas: 1\n  memory: 1\nweb:\n  image: nginx\n  replicas: 1\n  memory: 1\n";
/// The replicas of `web` were changed to 9.
const WEB_AND_API: &str =
    "{{ x }}\napi:\n  image: nginx\n  replicas: 1\n  memory: 1\nweb:\n  image: nginx\n  replicas: 9\n  memory: 1\n";

/// A folder in which nothing of this computer is used.
struct Place(Workplace);

impl Place {
    fn new(files: &[(&str, &str)]) -> Place {
        let mut place = Workplace::new(files);
        let program = Path::new(env!("CARGO_BIN_EXE_confq")).parent().unwrap();
        let search = std::env::var_os("PATH").unwrap();
        let folders = [program.to_path_buf()]
            .into_iter()
            .chain(std::env::split_paths(&search));
        let search = std::env::join_paths(folders).unwrap();
        place.set("PATH", search.to_str().unwrap());
        let home = place.home();
        place.set("XDG_CONFIG_HOME", home.join(".config").to_str().unwrap());
        // the folder for the tests can be in a repository
        place.set(
            "GIT_CEILING_DIRECTORIES",
            place.path("").parent().unwrap().to_str().unwrap(),
        );
        for (name, value) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "test"),
            ("GIT_AUTHOR_EMAIL", "test@example.org"),
            ("GIT_COMMITTER_NAME", "test"),
            ("GIT_COMMITTER_EMAIL", "test@example.org"),
            ("GIT_EDITOR", "true"),
        ] {
            place.set(name, value);
        }
        Place(place)
    }

    /// A repository with two branches that both changed the file, and confq as its merge.
    fn with_branches(name: &str, base: &str, ours: &str, theirs: &str) -> Place {
        let place = Place::new(&[(name, base)]);
        place.git(&["init", "-q", "-b", "main"]).says(0, &[]);
        // Windows would change the line ends
        place.git(&["config", "core.autocrlf", "false"]).says(0, &[]);
        place.commit("base");
        place.git(&["checkout", "-q", "-b", "other"]).says(0, &[]);
        place.0.write(name, theirs);
        place.commit("theirs");
        place.git(&["checkout", "-q", "main"]).says(0, &[]);
        place.0.write(name, ours);
        place.commit("ours");
        place.0.run(&["merge", "--install"]).says(0, &[]);
        place
    }

    /// Puts a script in front of the program with this name.
    #[cfg(unix)]
    fn with_program(&mut self, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let program = self.0.home().join("bin").join(name);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        let search = format!(
            "{}:{}",
            program.parent().unwrap().display(),
            std::env::var("PATH").unwrap()
        );
        self.0.set("PATH", &search);
    }

    fn commit(&self, name: &str) {
        self.git(&["add", "-A"]).says(0, &[]);
        self.git(&["commit", "-q", "-m", name]).says(0, &[]);
    }

    fn git(&self, arguments: &[&str]) -> Ran {
        self.0.finish(self.0.command_of("git", arguments).output().unwrap())
    }

    /// The files that git still calls a conflict.
    fn unmerged(&self) -> String {
        self.git(&["diff", "--name-only", "--diff-filter=U"]).output
    }
}
