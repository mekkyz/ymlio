//! Reads the files with examples: `=== title`, a text, and after `->` what the library says about it.
#![allow(clippy::unwrap_used, clippy::string_slice, reason = "a test may panic")]

pub(crate) mod merges;

/// The file shows invisible characters as `<TAB>` and `<U+00A0>`.
fn text_of(written: &str) -> String {
    let mut text = written.replace("<TAB>", "\t").replace("<NBSP>", "<U+00A0>");
    while let Some(start) = text.find("<U+") {
        let end = start + text[start..].find('>').unwrap();
        let character = u32::from_str_radix(&text[start + 3..end], 16).unwrap();
        text.replace_range(start..=end, &char::from_u32(character).unwrap().to_string());
    }
    text
}

fn cases(file: &str) -> impl Iterator<Item = (&str, String)> {
    let cases = file.trim_start_matches("=== ").split("\n=== ");
    cases.map(|case| {
        let (title, rest) = case.split_once('\n').unwrap();
        let text = rest.split("\n-> ").next().unwrap();
        (title, text.trim_end_matches('\n').to_string() + "\n")
    })
}

pub(crate) fn texts(file: &str) -> Vec<String> {
    let file = std::fs::read_to_string(file).unwrap();
    cases(&file).map(|(_, text)| text_of(&text)).collect()
}

/// Compares the whole file word for word, or writes it again if the variable `renew` is set.
pub(crate) fn check(file: &str, renew: &str, say: impl Fn(&str) -> String) {
    let expected = std::fs::read_to_string(file).unwrap();
    let mut found = String::new();
    for (title, text) in cases(&expected) {
        found.push_str(&format!("=== {title}\n{text}{}", say(&text_of(&text))));
    }
    if std::env::var_os(renew).is_some() {
        std::fs::write(file, &found).unwrap();
        return;
    }
    for (found, expected) in found.split("\n=== ").zip(expected.split("\n=== ")) {
        assert_eq!(found.trim_end(), expected.trim_end());
    }
}
