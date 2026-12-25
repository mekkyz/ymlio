//! Which files are read as `.env` or as INI.

use super::{Form, Settings};
use crate::program::PROGRAM;
use crate::tree::{Kind, Style};

/// The files of Python tools, which are read with `configparser`.
const PYTHON: [&str; 8] = [
    "setup.cfg",
    "tox.ini",
    "pytest.ini",
    "mypy.ini",
    ".flake8",
    ".coveragerc",
    ".pylintrc",
    "pylintrc",
];

/// Files with a name of INI and with rules of their own.
const OTHERS: [&str; 3] = ["php.ini", "desktop.ini", "browscap.ini"];

/// The last part of a path, in small letters.
fn file_of(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.to_ascii_lowercase()
}

/// `.env`, `.env.local` and `web.env`, but not `.envrc`, which is a script.
fn is_env_name(name: &str) -> bool {
    let file = file_of(name);
    file == ".env" || file.starts_with(".env.") || file.ends_with(".env")
}

/// True for a file that only shows which names are needed, such as `.env.example`. It is mostly in git.
pub fn is_env_example(name: &str) -> bool {
    const ENDS: [&str; 5] = ["example", "sample", "template", "dist", "schema"];
    is_env_name(name) && file_of(name).split('.').any(|part| ENDS.contains(&part))
}

/// Names such as `app.conf`, which only some INI files have.
fn needs_proof(name: &str) -> bool {
    [".conf", ".cfg", ".cnf"].iter().any(|end| file_of(name).ends_with(end)) && file_of(name) != "setup.cfg"
}

impl Settings {
    /// What the name of a file says about it. A `.conf` file can be something else, see [`Settings::of`].
    pub fn of_name(name: &str) -> Option<Settings> {
        let file = file_of(name);
        let place = name.replace('\\', "/");
        let is_aws = place.ends_with(".aws/credentials");
        // also .git/modules/lib/config and ~/.config/git/config
        let is_git = file == "config" && place.contains(".git/") || place.ends_with("git/config");
        let (form, has_passwords) = match file.as_str() {
            _ if is_env_name(name) => (Form::Env, true),
            ".npmrc" => (Form::Npm, true),
            // a url can have a token in it
            ".gitconfig" | "gitconfig" => (Form::Git, true),
            _ if is_git => (Form::Git, true),
            ".gitmodules" | ".lfsconfig" => (Form::Git, false),
            ".pypirc" => (Form::Python, true),
            ".my.cnf" | ".odbc.ini" | "odbc.ini" => (Form::Ini, true),
            _ if is_aws => (Form::Ini, true),
            file if PYTHON.contains(&file) => (Form::Python, false),
            file if OTHERS.contains(&file) => return None,
            file if file.ends_with(".ini") || needs_proof(name) => (Form::Ini, false),
            _ => return None,
        };
        Some(Settings {
            form,
            has_passwords,
            has_all_lists: false,
            // a .my.cnf with a mistake is still full of passwords
            needs_proof: needs_proof(name) && !has_passwords,
        })
    }

    /// By the name and the text, see [`Settings::can_read`].
    pub fn of(name: &str, text: &str) -> Option<Settings> {
        Settings::of_name(name).filter(|settings| settings.can_read(text))
    }

    /// False for a text that is a map or a list in YAML, which stays YAML as in 1.0, and for one that is no INI.
    pub fn can_read(self, text: &str) -> bool {
        let tree = crate::parse(text);
        // MESSAGE=hello: world is no map, and [server] alone is no list
        let is_line = |(key, _)| tree.value(key).contains('=');
        let is_yaml = tree.problems().is_empty()
            && tree.first_root().is_some_and(|root| {
                let node = tree.node(root);
                node.is_collection()
                    && !tree.entries(root).any(is_line)
                    && (node.kind == Kind::Map || node.style == Style::Block)
            });
        !is_yaml && !(self.needs_proof && self.why_no_ini(text).is_some())
    }

    /// One sentence for a file that has a name of INI, but is none.
    pub fn why_not(name: &str, text: &str) -> Option<String> {
        if OTHERS.contains(&file_of(name).as_str()) {
            return Some(format!(
                "this file has rules of its own, and {PROGRAM} does not know them"
            ));
        }
        let settings = Settings::of_name(name).filter(|settings| settings.needs_proof)?;
        let reason = settings.why_no_ini(text)?;
        Some(format!("this is neither YAML nor INI, because {reason}"))
    }

    fn why_no_ini(self, text: &str) -> Option<String> {
        let reading = match self.read(text) {
            Ok(reading) => reading,
            Err(problem) => {
                let line = problem.place.map_or(1, |place| place.line);
                return Some(format!("{} (line {line})", problem.message));
            }
        };
        let is_word = |key: &str| {
            key.chars()
                .all(|letter| letter.is_alphanumeric() || "_-.!/".contains(letter))
        };
        let is_odd = |entry: &&super::Entry| entry.value.is_none() && !is_word(entry.key);
        let odd = reading.entries.iter().find(is_odd).map(|entry| entry.span);
        match odd.or(reading.useless.first().copied()) {
            _ if reading.sections.is_empty() && reading.includes.is_empty() => {
                Some("it has no line such as [section]".into())
            }
            Some(span) => Some(format!("line {} is no key = value", reading.place(span).line)),
            None => None,
        }
    }
}

/// `php.extension[][0]` with the quotes that a path needs, as in `php."extension[]"[0]`.
pub fn with_list_names(typed: &str) -> String {
    let mut path = String::new();
    let (mut start, mut is_quoted, mut depth) = (0, false, 0);
    let mut rest = typed;
    while let Some(letter) = rest.chars().next() {
        let is_name = path.len() > start && !path.ends_with(['"', ']']);
        if !is_quoted && depth == 0 && is_name && rest.starts_with("[]") {
            path.insert(start, '"');
            path.push_str("[]\"");
            rest = rest.get(2..).unwrap_or_default();
            continue;
        }
        match letter {
            '"' => is_quoted = !is_quoted,
            '[' if !is_quoted => depth += 1,
            ']' if !is_quoted => depth -= 1,
            // the value of a condition
            '=' if !is_quoted && depth == 0 => break,
            _ => {}
        }
        path.push(letter);
        if letter == '.' && !is_quoted {
            start = path.len();
        }
        rest = rest.get(letter.len_utf8()..).unwrap_or_default();
    }
    path + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_name_gets_quotes() {
        for (typed, expected) in [
            ("a.b[]", "a.\"b[]\""),
            ("a.é[][0]", "a.\"é[]\"[0]"),
            ("b[][+]", "\"b[]\"[+]"),
            ("a[].b[][*]=c[]", "\"a[]\".\"b[]\"[*]=c[]"),
            ("a.\"b[]\"[1]", "a.\"b[]\"[1]"),
            ("a[0][]", "a[0][]"),
            ("[]", "[]"),
            ("a[x=b[]].c", "a[x=b[]].c"),
            ("a.b", "a.b"),
        ] {
            assert_eq!(with_list_names(typed), expected, "{typed}");
        }
    }

    #[test]
    fn the_name_and_the_text_decide() {
        let of =
            |name: &str, text: &str| Settings::of(name, text).map(|settings| (settings.form, settings.has_passwords));
        let ini = "[s]\na = 1\n";
        for (name, text, expected) in [
            (".env", "A=1\n", Some((Form::Env, true))),
            ("a/.env.local", "A=b: c\n", Some((Form::Env, true))),
            (".env", "A: 1\n", None),
            (".envrc", "A=1\n", None),
            ("app.INI", "[s]\n", Some((Form::Ini, false))),
            ("app.ini", "s:\n  a: 1\n", None),
            ("app.yml", "A=1\n", None),
            ("app.conf", ini, Some((Form::Ini, false))),
            ("app.conf", "a = 1\n", None),
            ("nginx.conf", "http {\n  a b;\n}\n", None),
            ("app.cfg", "[s]\nwhat is this\n", None),
            ("my.cnf", "!includedir /etc/my.cnf.d\n", Some((Form::Ini, false))),
            ("app.cfg", "s:\n  a: 1\n", None),
            ("setup.cfg", ini, Some((Form::Python, false))),
            ("C:\\x\\tox.ini", ini, Some((Form::Python, false))),
            ("php.ini", ini, None),
            (".npmrc", "a=1\n", Some((Form::Npm, true))),
            (".pypirc", ini, Some((Form::Python, true))),
            ("/home/me/.aws/credentials", ini, Some((Form::Ini, true))),
            ("credentials", ini, None),
            ("a/.gitconfig", ini, Some((Form::Git, true))),
            (".git/config", ini, Some((Form::Git, true))),
            ("shop/.git/modules/lib/config", ini, Some((Form::Git, true))),
            (".config/git/config", ini, Some((Form::Git, true))),
            (".gitmodules", ini, Some((Form::Git, false))),
            ("config", ini, None),
        ] {
            assert_eq!(of(name, text), expected, "{name} {text:?}");
        }
    }

    #[test]
    fn a_file_that_is_no_ini_is_explained() {
        for (name, text, expected) in [
            ("x.conf", "a b;\n", Some("it has no line such as [section]")),
            ("x.conf", "[s]\na = 1\nwhat is this\n", Some("line 3 is no key = value")),
            ("x.conf", "[s\na = 1\n", Some("this section has no ] (line 1)")),
            ("php.ini", "[s]\n", Some("rules of its own")),
            ("x.conf", "[s]\na = 1\n", None),
            ("x.txt", "a b\n", None),
        ] {
            let reason = Settings::why_not(name, text);
            let fits = reason
                .as_ref()
                .map(|reason| expected.is_some_and(|expected| reason.contains(expected)));
            assert_eq!(fits, expected.map(|_| true), "{name} {text:?} {reason:?}");
        }
    }
}
