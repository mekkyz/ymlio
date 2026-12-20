//! A repair makes a text readable, invents no words, and says where the cause is.

use ymlio_core::parse;

/// The letters and digits of a line. A repair mostly touches the marks and the blanks around them.
fn words(line: &str) -> String {
    line.chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// True if one is the other with some letters left out.
fn is_shorter(short: &str, long: &str) -> bool {
    let mut letters = long.chars();
    short.chars().all(|letter| letters.any(|other| other == letter))
}

/// The first line that has nothing to do with a line of the old text. Only a key can be new, such as a forgotten `steps:` or
/// the long form `Fn::ImportValue:` of a tag.
fn invented<'t>(old: &str, new: &'t str) -> Option<&'t str> {
    let old: Vec<String> = old.split(['\n', '\r']).map(words).collect();
    let is_known = |line: &str| {
        let words = words(line);
        line.trim_end().ends_with(':')
            || line.trim_start().starts_with("Fn::")
            || old.contains(&words)
            || old
                .iter()
                .any(|old| is_shorter(old, &words) && !old.is_empty() || is_shorter(&words, old))
    };
    new.split(['\n', '\r']).find(|line| !is_known(line))
}

pub fn repairs(input: &[u8]) {
    let Ok(text) = ymlio_core::text::decode(input) else {
        return;
    };
    let repairs = parse(text).repairs();
    assert!(repairs.len() <= 3);
    for repair in repairs {
        let what = format!("{text:?}\nbecame\n{:?}", repair.text);
        assert!(
            parse(&repair.text).problems().is_empty(),
            "the repaired text is still broken, {what}"
        );
        assert_eq!(invented(text, &repair.text), None, "a line is new, {what}");
        for cause in &repair.causes {
            let place = cause.place.expect("a cause needs its place");
            assert!(text.is_char_boundary(place.offset), "{cause} cuts a character, {what}");
            assert!(!cause.message.ends_with('.') && !cause.hint.is_empty(), "{cause}");
        }
    }
}
