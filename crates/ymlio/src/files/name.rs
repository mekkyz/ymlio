//! Which names are safe, and which ones are the same file for some systems.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use unicode_normalization::UnicodeNormalization;
use ymlio_core::Problem;
use ymlio_core::text::excerpt;

const LONGEST_PART: usize = 255;
const FORBIDDEN_ON_WINDOWS: &str = "<>:\"|?*";

/// The file that holds the lock and the notes of a run. It is only there while one works, or after one was killed.
pub(super) const CONTROL_FILE: &str = ".ymlio-unfinished";

/// Always the same name, so the next repair removes it if one is killed.
pub(super) const OWNER_TEST: &str = ".ymlio-0000000000000000-0.new";

/// The name without `./`, or what is wrong with it.
pub(super) fn clean(name: &str, windows: bool) -> Result<String, Problem> {
    let wrong =
        |what: String, hint: &str| Problem::new("file-name", format!("the file name {} {what}", excerpt(name)), hint);
    if name.is_empty() {
        return Err(wrong("is empty".into(), "give the file a name"));
    }
    if name.chars().any(char::is_control) {
        let what = "contains a control character such as a line break";
        return Err(wrong(what.into(), "choose another name"));
    }
    if name.contains('\\') {
        return Err(wrong("contains a backslash".into(), "use \"/\" between folders"));
    }
    if name.starts_with('/') {
        let hint = "remove the \"/\" at the start, names are relative to the target folder";
        return Err(wrong("is an absolute path".into(), hint));
    }
    if starts_with_drive_letter(name) {
        return Err(wrong(
            "starts with a drive letter".into(),
            "names are relative to the target folder",
        ));
    }
    if windows && name.contains(|letter| FORBIDDEN_ON_WINDOWS.contains(letter)) {
        let what = format!("contains one of the characters {FORBIDDEN_ON_WINDOWS}, which Windows does not allow");
        return Err(wrong(what, "choose another name"));
    }
    let mut kept = Vec::new();
    for part in name.split('/') {
        if let Err((what, hint)) = check_part(part) {
            return Err(wrong(what, hint));
        }
        if !matches!(part, "" | ".") {
            kept.push(part);
        }
    }
    if name.ends_with('/') || name.ends_with("/.") || kept.is_empty() {
        return Err(wrong("is a folder".into(), "add a file name"));
    }
    Ok(kept.join("/"))
}

fn check_part(part: &str) -> Result<(), (String, &'static str)> {
    let choose = "choose another name";
    if matches!(part, "" | ".") {
        return Ok(());
    }
    if part == ".." {
        return Err(("contains \"..\"".into(), "names cannot lead out of the target folder"));
    }
    if part.ends_with(['.', ' ']) {
        let what = format!(
            "has a dot or a space at the end of {}, which Windows removes",
            excerpt(part)
        );
        return Err((what, choose));
    }
    if part.len() > LONGEST_PART {
        let what = format!("has a part that is longer than {LONGEST_PART} bytes");
        return Err((what, "choose a shorter name"));
    }
    if is_device(part) {
        let what = format!("uses {}, which is a device on Windows and not a file", excerpt(part));
        return Err((what, choose));
    }
    if is_git(part) {
        return Err(("leads into the data of git".into(), choose));
    }
    if is_own(&part.to_ascii_lowercase()) {
        return Err(("is used by ymlio itself while it writes".into(), choose));
    }
    Ok(())
}

pub(super) fn is_git(part: &str) -> bool {
    part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case("git~1")
}

fn starts_with_drive_letter(name: &str) -> bool {
    let mut letters = name.chars();
    letters.next().is_some_and(|letter| letter.is_ascii_alphabetic()) && letters.next() == Some(':')
}

/// Also finds names with an extension, such as `nul.yml`.
fn is_device(part: &str) -> bool {
    let stem = part
        .split(['.', ':'])
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    let mut port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .unwrap_or_default()
        .chars();
    matches!((port.next(), port.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
}

/// The same text for names that Windows or macOS take for one file: upper case and the form of `é` do not count.
pub fn folded(name: &str) -> String {
    name.nfd()
        .map(|letter| single(letter.to_uppercase()).unwrap_or(letter))
        .map(|letter| single(letter.to_lowercase()).unwrap_or(letter))
        .collect()
}

fn single(mut letters: impl Iterator<Item = char>) -> Option<char> {
    let first = letters.next()?;
    letters.next().is_none().then_some(first)
}

/// `a` and `a/b` for `a/b/c.yml`.
pub(super) fn parents(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('/').filter_map(|(at, _)| name.get(..at))
}

/// The folder and the last part of a name, the folder is empty at the top.
pub(super) fn halves(name: &str) -> (&str, &str) {
    name.rsplit_once('/').unwrap_or(("", name))
}

/// A number that no other run has.
pub(super) fn random() -> String {
    format!("{:016x}", RandomState::new().build_hasher().finish())
}

/// The name of the new content of a file before it gets its place.
pub(super) fn new_copy(name: &str, run: &str, number: usize) -> String {
    beside(name, &format!(".ymlio-{run}-{number}.new"))
}

/// The second name of the old content until everything is written.
pub(super) fn old_copy(name: &str, run: &str, number: usize) -> String {
    beside(name, &format!(".ymlio-{run}-{number}.old"))
}

fn beside(name: &str, other: &str) -> String {
    match halves(name) {
        ("", _) => other.into(),
        (folder, _) => format!("{folder}/{other}"),
    }
}

/// True for the files that a run needs for itself. Whoever reads a folder has to leave them out.
pub fn is_own(name: &str) -> bool {
    if name == CONTROL_FILE {
        return true;
    }
    let middle = name
        .strip_prefix(".ymlio-")
        .and_then(|rest| rest.strip_suffix(".new").or(rest.strip_suffix(".old")));
    middle
        .and_then(|middle| middle.split_once('-'))
        .is_some_and(|(run, number)| is_run(run) && is_number(number))
}

pub(super) fn is_run(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Names may be very long, messages not.
pub(super) fn shown(name: &str) -> String {
    const LONGEST: usize = 200;
    match name.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", name.get(..end).unwrap_or_default()),
        None => name.into(),
    }
}

/// Puts line breaks and other special characters into a form that fits on one line.
pub(super) fn escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter == '%' || letter.is_control() {
            result.push_str(&format!("%{:02x}", u32::from(letter)));
        } else {
            result.push(letter);
        }
    }
    result
}

/// The text before [`escape`].
pub(super) fn unescape(text: &str) -> Option<String> {
    let mut pieces = text.split('%');
    let mut result = String::from(pieces.next()?);
    for piece in pieces {
        let number = u8::from_str_radix(piece.get(..2)?, 16).ok()?;
        result.push(char::from(number));
        result.push_str(piece.get(2..)?);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_names_are_cleaned() {
        let longest = "a".repeat(255);
        for (name, expected) in [
            ("a.yml", "a.yml"),
            ("./.prettierrc", ".prettierrc"),
            ("folder/b.yml", "folder/b.yml"),
            ("a/./b//c.yml", "a/b/c.yml"),
            ("..a.yml", "..a.yml"),
            ("a..b/c...d.yml", "a..b/c...d.yml"),
            ("größe/übung 😀.yml", "größe/übung 😀.yml"),
            (".github/workflows/a.yml", ".github/workflows/a.yml"),
            (".gitignore", ".gitignore"),
            ("console.yml", "console.yml"),
            ("com10.yml", "com10.yml"),
            ("common.yml", "common.yml"),
            ("lpt.yml", "lpt.yml"),
            ("nullable/aux-1.yml", "nullable/aux-1.yml"),
            ("system:node.yml", "system:node.yml"),
            ("-o.yml", "-o.yml"),
            (".ymlio-notes.yml", ".ymlio-notes.yml"),
            (&longest, &longest),
        ] {
            assert_eq!(clean(name, false).as_deref(), Ok(expected), "{name:?}");
        }
    }

    #[test]
    fn bad_names_are_refused() {
        let long = "ü".repeat(128);
        for (name, expected) in [
            ("", "is empty"),
            (".", "is a folder"),
            ("./", "is a folder"),
            ("a/", "is a folder"),
            ("a/.", "is a folder"),
            ("..", "contains \"..\""),
            ("../a.yml", "contains \"..\""),
            ("a/../b.yml", "contains \"..\""),
            ("a/../../b.yml", "contains \"..\""),
            ("./../a.yml", "contains \"..\""),
            ("a/..", "contains \"..\""),
            (".. /a.yml", "dot or a space"),
            (".../a.yml", "dot or a space"),
            ("/etc/passwd", "absolute path"),
            ("//server/share/a.yml", "absolute path"),
            ("..\\a.yml", "backslash"),
            ("a\\b.yml", "backslash"),
            ("\\\\server\\share\\a.yml", "backslash"),
            ("\\\\?\\C:\\a.yml", "backslash"),
            ("C:\\a.yml", "backslash"),
            ("C:/a.yml", "drive letter"),
            ("c:a.yml", "drive letter"),
            ("z:", "drive letter"),
            ("a\0.yml", "control character"),
            ("a\nb.yml", "control character"),
            ("a\u{85}b.yml", "control character"),
            ("nul", "device"),
            ("NUL.yml", "device"),
            ("Con.tar.gz", "device"),
            ("aux .yml", "device"),
            ("folder/prn.yml", "device"),
            ("com1/a.yml", "device"),
            ("COM0.yml", "device"),
            ("LPT9.yml", "device"),
            ("lpt².yml", "device"),
            ("CONIN$", "device"),
            ("nul:stream", "device"),
            ("a.yml.", "dot or a space"),
            ("a.yml ", "dot or a space"),
            ("folder /a.yml", "dot or a space"),
            (".git/config", "data of git"),
            ("a/.GIT/hooks/x", "data of git"),
            (".git", "data of git"),
            ("GIT~1/config", "data of git"),
            (".ymlio-unfinished", "used by ymlio itself"),
            ("a/.YMLIO-0123456789abcdef-1.old", "used by ymlio itself"),
            (&long, "longer than 255 bytes"),
        ] {
            let problem = clean(name, false).unwrap_err();
            assert!(problem.message.contains(expected), "{name:?} says {problem}");
            assert!(!problem.hint.is_empty());
        }
    }

    #[test]
    fn windows_allows_less() {
        for name in [
            "a.yml:stream",
            "a.yml::$DATA",
            "system:node.yml",
            "a?.yml",
            "a*.yml",
            "a\"b.yml",
            "a<b.yml",
            "a|b.yml",
        ] {
            assert!(
                clean(name, true)
                    .unwrap_err()
                    .message
                    .contains("Windows does not allow"),
                "{name}"
            );
        }
        assert!(clean("folder/a.yml", true).is_ok());
    }

    #[test]
    fn a_clean_name_stays_below_the_folder() {
        let pieces = [
            "a", "..", ".", "/", "\\", "C:", "nul", " ", "é", "//", ".yml", "\u{202e}", ".git",
        ];
        for first in pieces {
            for second in pieces {
                for third in pieces {
                    let name = format!("{first}{second}{third}");
                    let Ok(cleaned) = clean(&name, true) else { continue };
                    assert_eq!(clean(&cleaned, true).as_deref(), Ok(cleaned.as_str()), "{name:?}");
                    let path = std::path::Path::new(&cleaned);
                    let is_normal = |part| matches!(part, std::path::Component::Normal(_));
                    assert!(
                        path.components().all(is_normal) && !cleaned.is_empty(),
                        "{name:?} leads to {cleaned:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn upper_case_and_the_form_of_a_letter_do_not_count() {
        for (first, second) in [
            ("a.yml", "A.YML"),
            ("größe", "GRÖßE"),
            ("k", "\u{212a}"),
            ("σ", "ς"),
            ("é", "e\u{301}"),
            ("É", "e\u{301}"),
            ("한", "\u{1112}\u{1161}\u{11ab}"),
            ("が", "か\u{3099}"),
            ("ậ", "â\u{323}"),
        ] {
            assert_eq!(folded(first), folded(second), "{first} and {second}");
        }
        for (first, second) in [("a-b", "a_b"), ("e", "é"), ("straße", "strasse")] {
            assert_ne!(folded(first), folded(second), "{first} and {second}");
        }
    }

    #[test]
    fn only_own_files_are_own_files() {
        let run = random();
        assert!(
            is_own(CONTROL_FILE)
                && is_own(OWNER_TEST)
                && is_own(&new_copy("a.yml", &run, 0))
                && is_own(&old_copy("a.yml", &run, 12))
        );
        assert_eq!(
            old_copy("a/b/c.yml", "0123456789abcdef", 7),
            "a/b/.ymlio-0123456789abcdef-7.old"
        );
        for name in [
            ".ymlio-0123456789abcdef-.old",
            ".ymlio-0123456789abcdef-1.yml",
            ".ymlio-0123456789ABCDEF-1.old",
            ".ymlio-123-1.old",
            ".ymlio-0123456789abcdef-1x.old",
            ".ymlio-.old",
            "x.ymlio-0123456789abcdef-1.old",
            ".ymlio",
        ] {
            assert!(!is_own(name), "{name}");
        }
        assert_ne!(random(), random());
    }

    #[test]
    fn every_name_fits_on_one_line_and_comes_back() {
        for name in ["a.yml", "100%.yml", "%25", "a\nb\t\u{7f}\u{85}ü😀", ""] {
            let escaped = escape(name);
            assert!(!escaped.chars().any(char::is_control), "{escaped:?}");
            assert_eq!(unescape(&escaped).as_deref(), Some(name));
        }
        for wrong in ["%", "%1", "%zz", "a%é"] {
            assert_eq!(unescape(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_long_name_is_shortened_in_the_message() {
        let problem = clean(&"ä".repeat(50_000), false).unwrap_err();
        assert!(
            problem.to_string().len() < 400 && problem.hint.contains("shorter name"),
            "{problem}"
        );
        assert_eq!(shown(&"ä".repeat(300)).chars().count(), 201);
    }
}
