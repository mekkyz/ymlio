//! A folder with files, in which the tests run the built program. It needs `cfg(test)`, or clippy refuses `unwrap`.
#![allow(dead_code, reason = "each test program uses only a part of it")]

pub(crate) mod json;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{PathBuf, absolute};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const COMPOSE: &str = "# demo\nservices:\n  web:\n    image: 'nginx:1.25' # the page\n    ports: [\"80:80\", 443]\n\n    \
                           environment:\n      DEBUG: no\n  db:\n    image: postgres\n";

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Workplace {
    root: PathBuf,
    environment: Vec<(String, String)>,
}

pub(crate) struct Ran {
    pub(crate) code: i32,
    pub(crate) output: String,
    pub(crate) messages: String,
}

impl Workplace {
    pub(crate) fn new(files: &[(&str, &str)]) -> Workplace {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("commands-{}-{number}", std::process::id());
        let place = Workplace {
            root: absolute(env!("CARGO_TARGET_TMPDIR")).unwrap().join(name),
            environment: Vec::new(),
        };
        for folder in ["files", "temporary", "home"] {
            fs::create_dir_all(place.root.join(folder)).unwrap();
        }
        for (name, content) in files {
            place.write(name, content);
        }
        place
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join("files").join(name)
    }

    pub(crate) fn write(&self, name: &str, content: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub(crate) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// Sets a variable for all runs after this.
    pub(crate) fn set(&mut self, name: &str, value: &str) {
        self.environment.push((name.into(), value.into()));
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        self.command_of(env!("CARGO_BIN_EXE_confq"), arguments)
    }

    /// Another program in the same folder and with the same variables.
    pub(crate) fn command_of(&self, program: &str, arguments: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(arguments).current_dir(self.path("")).stdin(Stdio::null());
        for variable in ["CI", "NO_COLOR", "VISUAL", "CONFQ_COMPLETE"] {
            command.env_remove(variable);
        }
        command
            .env("TMPDIR", self.root.join("temporary"))
            .env("EDITOR", "false")
            .env("HOME", self.root.join("home"))
            .env("LOCALAPPDATA", self.root.join("home"))
            .env_remove("XDG_STATE_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("GIT_CONFIG_GLOBAL");
        command.envs(self.environment.iter().cloned());
        command
    }

    /// What the tab key offers for the last of these words, as the script for bash asks.
    pub(crate) fn tab(&self, words: &[&str]) -> Ran {
        let mut command = self.command(&[&["--", "confq"], words].concat());
        self.finish(command.env("CONFQ_COMPLETE", "bash").output().unwrap())
    }

    pub(crate) fn run(&self, arguments: &[&str]) -> Ran {
        self.finish(self.command(arguments).output().unwrap())
    }

    pub(crate) fn run_with(&self, input: &str, arguments: &[&str]) -> Ran {
        self.feed(self.command(arguments), input)
    }

    fn feed(&self, mut command: Command, input: &str) -> Ran {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        // fails if the program ends before it has read everything
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        self.finish(child.wait_with_output().unwrap())
    }

    /// With the 1 MB of stack that Windows gives a program. Linux and macOS give 8 MB.
    pub(crate) fn run_with_small_stack(&self, input: &str, arguments: &[&str]) -> Ran {
        let (program, arguments) = with_small_stack(arguments);
        self.feed(self.command_of(program, &arguments), input)
    }

    /// Also checks that no temporary file is left.
    pub(crate) fn finish(&self, output: Output) -> Ran {
        let left: Vec<_> = fs::read_dir(self.root.join("temporary")).unwrap().collect();
        assert!(left.is_empty(), "{left:?} is left");
        Ran {
            code: output.status.code().unwrap_or(-1),
            output: String::from_utf8(output.stdout).unwrap(),
            messages: String::from_utf8(output.stderr).unwrap(),
        }
    }

    /// Every file with its content, and every folder.
    pub(crate) fn all(&self) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut open = vec![self.path("")];
        while let Some(folder) = open.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path
                    .strip_prefix(self.path(""))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.is_dir() {
                    found.insert(format!("{name}/"), "folder".into());
                    open.push(path);
                } else {
                    found.insert(name, String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned());
                }
            }
        }
        found
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.all().into_keys().collect()
    }
}

/// The program to start and its arguments.
pub(crate) fn with_small_stack<'a>(arguments: &[&'a str]) -> (&'a str, Vec<&'a str>) {
    let program = env!("CARGO_BIN_EXE_confq");
    if cfg!(windows) {
        return (program, arguments.to_vec());
    }
    let start = ["-c", "ulimit -s 1024 && exec \"$0\" \"$@\"", program];
    ("sh", [&start, arguments].concat())
}

impl Drop for Workplace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Ran {
    /// Checks the exit code, the whole output and parts of the messages.
    #[track_caller]
    pub(crate) fn expect(&self, code: i32, output: &str, messages: &[&str]) -> &Ran {
        self.says(code, messages);
        assert_eq!(self.output, output, "the output");
        self
    }

    /// Checks the exit code and parts of the messages.
    #[track_caller]
    pub(crate) fn says(&self, code: i32, messages: &[&str]) -> &Ran {
        assert_eq!(self.code, code, "the exit code, with the messages: {}", self.messages);
        for message in messages {
            let found = self.messages.replace('\\', "/");
            assert!(
                found.contains(&message.replace('\\', "/")),
                "{message:?} is not in\n{}",
                self.messages
            );
        }
        self
    }
}
