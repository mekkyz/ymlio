//! Writes JSON strings.

use crate::invisible::is_unseen;
use crate::write::is_unsafe;
use std::fmt::Write as _;

/// A quoted JSON string. Control and invisible characters are escaped, so it is safe to print.
pub fn string(text: &str) -> String {
    with_escapes(text, is_unseen)
}

/// True if a text in quotes that YAML can read is JSON too.
pub(crate) fn is_string(quoted: &str) -> bool {
    let without_pairs = quoted.replace(r"\\", "");
    let mut escapes = without_pairs.split('\\').skip(1);
    quoted.starts_with('"')
        && !quoted.contains(|character| character < ' ')
        && escapes.all(|escape| escape.starts_with(['"', '/', 'b', 'f', 'n', 'r', 't', 'u']))
}

/// For writing to a file: escapes only what JSON or YAML requires.
pub(crate) fn string_for_file(text: &str) -> String {
    with_escapes(text, is_unsafe)
}

fn with_escapes(text: &str, is_escaped: impl Fn(char) -> bool) -> String {
    let mut json = String::with_capacity(text.len() + 2);
    json.push('"');
    for character in text.chars() {
        match character {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            _ if is_escaped(character) => {
                for unit in character.encode_utf16(&mut [0; 2]) {
                    // writing to a String cannot fail
                    let _ = write!(json, "\\u{unit:04x}");
                }
            }
            _ => json.push(character),
        }
    }
    json.push('"');
    json
}

#[cfg(test)]
mod tests {
    use super::{is_string, string, string_for_file};

    #[test]
    fn strings_have_escapes_where_json_or_a_person_needs_them() {
        assert_eq!(
            string("a\"\\\n\r\t\0\x7f\u{202e}\u{e0041}ü🎉"),
            r#""a\"\\\n\r\t\u0000\u007f\u202e\udb40\udc41ü🎉""#
        );
        assert_eq!(
            string_for_file("\"\0\u{85}\u{2028}\u{ffff}\u{a0}"),
            "\"\\\"\\u0000\\u0085\\u2028\\uffff\u{a0}\""
        );
    }

    #[test]
    fn some_texts_in_quotes_are_only_yaml() {
        for quoted in [r#""""#, r#""\\x \/ \" \u00e9 \n é""#] {
            assert!(is_string(quoted), "{quoted}");
        }
        for quoted in ["'a'", r#""\x41""#, r#""\\\e""#, "\"a\tb\"", "\"a\nb\""] {
            assert!(!is_string(quoted), "{quoted}");
        }
    }
}
