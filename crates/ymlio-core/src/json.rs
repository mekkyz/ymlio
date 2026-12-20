//! Text as a string of JSON.

use crate::invisible::is_unseen;
use std::fmt::Write as _;

/// A string of JSON with its quotes. Control characters and characters that nobody sees become escapes, so that the
/// result can be shown in a terminal.
///
/// ```
/// assert_eq!(ymlio_core::json::string("say \"hi\"\x1b"), r#""say \"hi\"\u001b""#);
/// ```
pub fn string(text: &str) -> String {
    with_escapes(text, is_unseen)
}

/// A string of JSON for a file, where only what is no normal text becomes an escape.
pub(crate) fn string_for_file(text: &str) -> String {
    let is_special =
        |character: char| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}' | '\u{FEFF}');
    with_escapes(text, is_special)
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
                    // writing into a String cannot fail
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
    use super::{string, string_for_file};

    #[test]
    fn strings_have_escapes_where_json_or_a_person_needs_them() {
        assert_eq!(
            string("a\"\\\n\r\t\0\x7f\u{202e}\u{e0041}ü🎉"),
            r#""a\"\\\n\r\t\u0000\u007f\u202e\udb40\udc41ü🎉""#
        );
        assert_eq!(
            string_for_file("\"\0\u{85}\u{2028}\u{a0}"),
            "\"\\\"\\u0000\\u0085\\u2028\u{a0}\""
        );
    }
}
