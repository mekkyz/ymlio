//! The name of the program in messages, because people copy the commands in them.

use std::ffi::OsStr;
use std::fmt::{Display, Formatter, Result};
use std::sync::atomic::{AtomicBool, Ordering};

const NAME: &str = "confq";
/// Its name before version 1.4. It works in every 1.x.
const OLD_NAME: &str = "ymlio";
static IS_OLD: AtomicBool = AtomicBool::new(false);

/// The name of the command that was typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Program;

/// For a text such as `format!("{PROGRAM} get")`.
pub const PROGRAM: Program = Program;

impl Program {
    /// `confq`, or `ymlio` if that was typed.
    pub fn name(self) -> &'static str {
        if self.is_old() { OLD_NAME } else { NAME }
    }

    /// True if the old name was typed.
    pub fn is_old(self) -> bool {
        IS_OLD.load(Ordering::Relaxed)
    }

    /// Takes the name from the first word of a command line, such as `/usr/bin/ymlio` or `ymlio.exe`.
    pub fn set(self, word: &OsStr) {
        IS_OLD.store(is_old_name(word), Ordering::Relaxed);
    }

    /// A text of the program itself with the typed name. Nothing from a file can be in it.
    pub fn typed_in(self, text: &str) -> String {
        with_name(text, self.name())
    }
}

impl Display for Program {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str(self.name())
    }
}

fn is_old_name(word: &OsStr) -> bool {
    let name = std::path::Path::new(word).file_stem();
    name.is_some_and(|name| name.eq_ignore_ascii_case(OLD_NAME))
}

/// The website has only one name.
fn with_name(text: &str, name: &str) -> String {
    const SITE: &str = "confq.dev";
    let parts: Vec<_> = text.split(SITE).map(|part| part.replace(NAME, name)).collect();
    parts.join(SITE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_name_is_known_in_every_folder() {
        for (word, expected) in [
            ("ymlio", true),
            ("/usr/bin/ymlio", true),
            ("./ymlio.exe", true),
            ("YMLIO.EXE", true),
            ("confq", false),
            ("/home/ymlio/confq", false),
            ("ymlio-new", false),
            ("", false),
        ] {
            assert_eq!(is_old_name(OsStr::new(word)), expected, "{word}");
        }
    }

    #[test]
    fn a_text_gets_the_typed_name_and_the_website_stays() {
        let text = "confq lsp, see https://confq.dev/docs/editors and 'confq lint'";
        assert_eq!(
            with_name(text, OLD_NAME),
            "ymlio lsp, see https://confq.dev/docs/editors and 'ymlio lint'"
        );
        assert_eq!(with_name(text, NAME), text);
    }
}
