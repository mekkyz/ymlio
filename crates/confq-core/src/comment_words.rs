//! What of a comment a message can show. A switched-off line or an old value can be a password, so a comment has to read like a
//! sentence, and each word of it that could be a password is `...`.

use crate::lines::slice;

/// What a line of a comment is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Line {
    /// Only signs, such as `# ---`.
    Empty,
    /// It could be a line of a file without its mark, such as `# port: 80`.
    Code,
    /// A sentence, with `...` for what could be a password.
    Words(String),
    /// Too short to tell it from an old value, or it is about a password.
    Unsure,
}

/// The text behind the mark of a comment, with its blanks.
pub(crate) fn inner_text(line: &str) -> &str {
    let line = line.trim();
    let line = line.strip_suffix("*/").unwrap_or(line);
    let line = line.strip_prefix("/*").unwrap_or(line);
    match line.chars().next() {
        Some('/') if line.starts_with("//") => line.trim_start_matches('/'),
        Some(mark @ ('#' | ';' | '*')) => line.trim_start_matches(mark),
        _ => line,
    }
}

pub(crate) fn read_line(line: &str, has_own_line: bool) -> Line {
    let text = inner_text(line).trim();
    if !text.contains(char::is_alphanumeric) {
        return Line::Empty;
    }
    // as in `# --- Database ---`
    let is_ruler = |sign: char| matches!(sign, '-' | '=' | '*' | '#' | '~' | '_' | '+' | '/' | ' ');
    let is_framed = text.chars().take(2).all(|sign| sign != ' ' && is_ruler(sign));
    let text = if is_framed { text.trim_matches(is_ruler) } else { text };
    // `TODO: ` and `never change this: ` are no keys, but a line of a file can follow them
    let mut answer = text;
    while let Some((label, rest)) = answer.split_once(':').filter(|(_, rest)| rest.starts_with([' ', '\t'])) {
        let rest = rest.trim();
        if !is_label(label) && !(is_address(rest) && is_reference(label)) {
            return Line::Code;
        }
        answer = rest;
    }
    let is_key = text
        .strip_suffix(':')
        .is_some_and(|key| !key.contains([' ', '\t']) && !is_label(key));
    if is_key || looks_like_code(text) || looks_like_code(answer) {
        return Line::Code;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    // `the port has to be: 80` can have an old value too
    let is_only_answer = answer.len() < text.len() && !answer.contains([' ', '\t']) && !is_address(answer);
    if is_only_answer || tells_old_value(&words) || words.iter().any(|word| is_word_of_secret(word)) {
        return Line::Unsure;
    }
    let hidden: Vec<bool> = words.iter().map(|word| !is_plain(word)).collect();
    let count = hidden.iter().filter(|is_hidden| **is_hidden).count();
    let named = words.iter().filter(|word| word.contains(char::is_alphabetic)).count();
    let is_sentence = match words.as_slice() {
        [word] => is_known_alone(word) || has_own_line && count == 0 && named == 1,
        [_, _] => count == 0 && named > 0,
        _ => count * 2 <= words.len() && named > 1,
    };
    if !is_sentence {
        return Line::Unsure;
    }
    let (mut shown, mut rest) = (String::new(), line.trim_end());
    for (word, is_hidden) in words.iter().zip(hidden) {
        let Some((before, behind)) = rest.split_once(word) else {
            return Line::Unsure;
        };
        shown.push_str(before);
        shown.push_str(if is_hidden { "..." } else { word });
        rest = behind;
    }
    Line::Words(shown + rest)
}

/// True for a word that is hardly an old value.
fn is_known_alone(word: &str) -> bool {
    const KNOWN: &[&str] = &[
        "deprecated",
        "deleted",
        "disabled",
        "experimental",
        "generated",
        "optional",
        "pinned",
        "required",
        "temporary",
        "unused",
    ];
    let bare = word.trim_matches(|sign: char| !sign.is_alphanumeric()).to_lowercase();
    KNOWN.contains(&bare.as_str()) || is_version(word) || is_address(word) && is_plain(word)
}

fn is_address(word: &str) -> bool {
    let is_one = !word.contains([' ', '\t']);
    is_one && ["https://", "http://"].iter().any(|start| word.starts_with(start))
}

/// True for a word that stands in front of an address in many comments.
fn is_reference(label: &str) -> bool {
    let label = label.trim_end_matches('.').to_lowercase();
    ["ref", "refs", "see", "doc", "docs", "link"].contains(&label.as_str())
}

/// True for words in front of a colon that are no key, such as `TODO` and `never change this`.
fn is_label(text: &str) -> bool {
    const LABELS: &[&str] = &[
        "note",
        "todo",
        "fixme",
        "hack",
        "warning",
        "warn",
        "important",
        "attention",
        "caution",
        "danger",
        "tip",
        "hint",
    ];
    // `note: ` in small letters can be a key
    let is_known = text.starts_with(char::is_uppercase) && LABELS.contains(&text.trim().to_lowercase().as_str());
    is_known || care_of(text, false) > Care::Nothing || text.split_whitespace().count() > 3
}

/// True for what a file has and a sentence has not, such as `- a`, `"a"`, `a = b` and `a {`.
fn looks_like_code(text: &str) -> bool {
    const FIRST: &[char] = &['[', ']', '{', '}', '&', '!', '|', '<', '>', '@', '%', '$'];
    const LAST: &[char] = &['{', '[', '|', '>', '\\'];
    let is_item = text
        .strip_prefix('-')
        .is_some_and(|item| item.starts_with([' ', '\t', '"', '\'']));
    let has_equals = |word: &str| word.contains('=') && (word == "=" || word.contains(char::is_alphanumeric));
    is_item
        || is_quoted_alone(text)
        || text.starts_with(FIRST)
        || text.ends_with(LAST)
        || ["{{", "<%", "${", " # "].iter().any(|mark| text.contains(mark))
        || text.split_whitespace().any(has_equals)
        || text.ends_with(',') && text.split_whitespace().count() < 3
}

/// True for `"a"`, `"a",` and `"a": 1`, and false for a sentence that starts with a word in quotes.
fn is_quoted_alone(text: &str) -> bool {
    let Some(quote) = text.chars().next().filter(|first| matches!(first, '"' | '\'' | '`')) else {
        return false;
    };
    let inside = slice(text, 1, text.len());
    let behind = inside.split_once(quote).map_or("", |(_, behind)| behind);
    let goes_on = behind.starts_with([' ', '\t']) && behind.trim_start().starts_with(char::is_alphabetic);
    !goes_on || behind.split_whitespace().count() < 2
}

/// True for `was always` and `it was always`, where an old value follows.
fn tells_old_value(words: &[&str]) -> bool {
    const OLD: &[&str] = &["was", "old", "previously", "formerly", "former"];
    let is_old = |word: &&&str| OLD.contains(&word.to_lowercase().trim_end_matches(':'));
    words.first().filter(is_old).is_some() || words.len() < 5 && words.get(1).filter(is_old).is_some()
}

/// True for words, short numbers, versions, paths of files and addresses without a query.
fn is_plain(word: &str) -> bool {
    let outer = |sign: char| !sign.is_alphanumeric() && !matches!(sign, '-' | '@' | '$');
    let word = word.trim_matches(outer);
    // as in `mysql -pPASSWORD`
    if word.starts_with('-') && !word.starts_with("--") && word.len() > 2 {
        return false;
    }
    let word = ["https://", "http://"]
        .iter()
        .find_map(|start| word.strip_prefix(start))
        .unwrap_or(word);
    let is_time = |part: &str| part.len() == 2 && part.bytes().all(|digit| digit.is_ascii_digit());
    if is_version(word) || word.split(':').all(is_time) {
        return true;
    }
    let pieces = word.split(|sign: char| ".-_/,+|#$()'\u{2019}".contains(sign));
    let pieces: Vec<&str> = pieces.filter(|piece| !piece.is_empty()).collect();
    let count = |is_like: fn(&str) -> bool| pieces.iter().filter(|piece| is_like(piece)).count();
    let is_mixed = |piece: &str| piece.contains(char::is_alphabetic) && piece.contains(char::is_numeric);
    count(is_mixed) <= 1
        && count(|piece| piece.contains(char::is_numeric)) <= 4
        && pieces.iter().all(|piece| is_plain_piece(piece))
}

fn is_plain_piece(piece: &str) -> bool {
    const UNITS: &[&str] = &[
        "", "s", "ms", "m", "h", "d", "x", "k", "K", "M", "G", "T", "Ki", "Mi", "Gi", "Ti", "kB", "KB", "MB", "GB",
        "TB", "KiB", "MiB", "GiB", "min", "px", "st", "nd", "rd", "th",
    ];
    if !piece.chars().all(char::is_alphanumeric) {
        return false;
    }
    let is_digit = |sign: char| sign.is_ascii_digit();
    if !piece.contains(char::is_numeric) {
        return reads_like_a_name(piece);
    }
    let unit = piece.trim_start_matches(is_digit);
    let is_amount = UNITS.contains(&unit) && piece.len() - unit.len() <= 5;
    // such as IPv6 and OAuth2
    let name = piece.trim_end_matches(is_digit);
    let is_name = name.chars().filter(char::is_ascii_uppercase).count() > 1 && name.chars().all(char::is_alphabetic);
    piece.len() <= 3 || is_amount || is_name && piece.len() <= 6 || is_version(piece)
}

/// True for `scheduler`, `maxReplicaCount` and `OpenSSL`. Random letters change between small and large ones all the time, or many without a
/// vowel stand in a row.
fn reads_like_a_name(word: &str) -> bool {
    const LONGEST: usize = 24;
    let length = |part: &str| part.chars().count();
    let parts = parts_of_name(word);
    if parts.iter().any(|part| length(part) > LONGEST) {
        return false;
    }
    let is_vowel = |letter: char| !letter.is_ascii_alphabetic() || "aeiouyAEIOUY".contains(letter);
    let in_a_row = word.split(is_vowel).map(str::len).max().unwrap_or(0);
    let is_short = |part: &&&str| length(part) < 3 || part.trim_end_matches('s').chars().all(char::is_uppercase);
    let has_long_parts = parts.iter().filter(is_short).count() < 2 && length(word) >= parts.len() * 3;
    length(word) < 7 || in_a_row < 6 && (parts.len() == 1 || has_long_parts)
}

/// `maxReplicaCount` as `max`, `Replica` and `Count`, and `HTTPServer` as `HTTP` and `Server`.
fn parts_of_name(word: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = word;
    while !rest.is_empty() {
        let small = rest.trim_start_matches(char::is_uppercase);
        let next = small.trim_start_matches(|letter: char| !letter.is_uppercase());
        let (large, count) = (rest.len() - small.len(), small.len() - next.len());
        let last = slice(rest, 0, large).chars().next_back().map_or(0, char::len_utf8);
        let length = match count {
            0 => large,
            // as in `podIPs`
            1 if large > last && small.starts_with('s') => large + 1,
            // the last large letter starts the next part
            _ if large > last => large - last,
            _ => large + count,
        };
        let (part, behind) = rest.split_at(length);
        parts.push(part);
        rest = behind;
    }
    parts
}

/// True for `v4`, `v4.6.2`, `1.27.0` and `v1beta1`.
fn is_version(word: &str) -> bool {
    let number = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let plain = ["alpha", "beta", "rc"]
        .iter()
        .fold(number.to_string(), |plain, name| plain.replace(name, "."));
    let parts: Vec<&str> = plain.split(['.', '-']).filter(|part| !part.is_empty()).collect();
    let is_number = |part: &&str| part.len() <= 4 && part.bytes().all(|digit| digit.is_ascii_digit());
    let has_sign = number.len() < word.len() || parts.len() > 2;
    has_sign
        && number.starts_with(|sign: char| sign.is_ascii_digit())
        && parts.len() <= 5
        && parts.iter().all(is_number)
}

/// How much care a comment asks for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Care {
    Nothing,
    /// Such as `never less than 3`, but not `services that do not start`.
    Warning,
    /// Such as `do not edit`, which is about everything below too.
    Ban,
}

/// `goes_on` is true if the sentence began on the line above.
pub(crate) fn care_of(comment: &str, goes_on: bool) -> Care {
    const BEFORE: &[&str] = &["please", "and", "but", "so", "or", "must", "should"];
    const BEHIND_NEVER: &[&str] = &[
        "less", "more", "fewer", "below", "above", "under", "over", "higher", "lower", "larger", "smaller", "set",
        "use",
    ];
    let words = words_with_starts(comment, goes_on);
    let word = |at: usize| words.get(at).map_or("", |(word, _)| word.as_str());
    let care = (0..words.len()).map(|at| {
        let before = at.checked_sub(1).map_or("", word);
        let is_start = words.get(at).is_some_and(|(_, is_start)| *is_start) || BEFORE.contains(&before);
        // as in `do not manually edit` and `must not be changed`
        let bans = |from: usize| (at + from..at + from + 2).any(|at| CHANGES.contains(&word(at)));
        let warns = |warns: bool| if warns { Care::Warning } else { Care::Nothing };
        match word(at) {
            "do" if is_start && word(at + 1) == "not" && bans(2) => Care::Ban,
            "don't" | "dont" if is_start && bans(1) => Care::Ban,
            "never" | "mustn't" if bans(1) => Care::Ban,
            "must" if word(at + 1) == "not" && bans(2) => Care::Ban,
            "generated" if at == 0 && !goes_on => Care::Ban,
            "auto-generated" | "autogenerated" => Care::Ban,
            "do" => warns(is_start && word(at + 1) == "not"),
            "don't" | "dont" => warns(is_start),
            "never" => warns(is_start || BEHIND_NEVER.contains(&word(at + 1))),
            "must" => warns(!matches!(before, "we" | "i")),
            "mustn't" => Care::Warning,
            "generated" => warns(matches!(word(at + 1), "by" | "file" | "code")),
            "sync" => warns(before == "in"),
            _ => Care::Nothing,
        }
    });
    care.max().unwrap_or(Care::Nothing)
}

const CHANGES: &[&str] = &[
    "change",
    "changed",
    "edit",
    "edited",
    "modify",
    "modified",
    "touch",
    "touched",
    "update",
    "updated",
    "remove",
    "removed",
    "delete",
    "deleted",
    "rename",
    "renamed",
    "move",
    "moved",
    "bump",
    "upgrade",
    "downgrade",
    "overwrite",
    "reorder",
];

/// The words in small letters, with true for the first one of a sentence or of a part of it.
fn words_with_starts(comment: &str, goes_on: bool) -> Vec<(String, bool)> {
    let mut words: Vec<(String, bool)> = Vec::new();
    let mut is_start = !goes_on;
    for word in comment.split_whitespace() {
        let bare = word.trim_matches(|sign: char| !sign.is_alphanumeric());
        if !bare.is_empty() {
            words.push((bare.to_lowercase().replace('\u{2019}', "'"), is_start));
        }
        is_start = match bare.is_empty() {
            // the mark of the comment is no word
            true => is_start || !words.is_empty(),
            false => ends_sentence(word),
        };
    }
    words
}

/// True at the end of a sentence or of a part of it.
pub(crate) fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?', ':', ',', ';', ')'])
}

/// True for a word such as `password`, also as a part of a longer one and in a few other languages.
pub(crate) fn is_word_of_secret(word: &str) -> bool {
    const SECRETS: &[&str] = &[
        "passw",
        "passphrase",
        "passcode",
        "pwd",
        "secret",
        "token",
        "credential",
        "apikey",
        "bearer",
        "authorization",
        "kennwort",
        "contrase",
        "wachtwoord",
        "пароль",
        "密码",
        "密碼",
        "パスワード",
    ];
    let word = word.to_lowercase();
    SECRETS.iter().any(|secret| word.contains(secret))
        || word.trim_matches(|sign: char| !sign.is_alphanumeric()) == "pin"
}

/// True for a key whose value is most likely a password, such as `apiKey`, `API_KEY` and `api-key`.
pub(crate) fn is_name_of_secret(name: &str) -> bool {
    const SECRETS: &[&str] = &["pass", "auth", "salt", "key", "dsn", "private", "pin"];
    let mut words = vec![String::new()];
    let mut was_small = false;
    for sign in name.chars() {
        if !sign.is_alphanumeric() || was_small && sign.is_uppercase() {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| sign.is_alphanumeric()) {
            word.extend(sign.to_lowercase());
        }
        was_small = sign.is_lowercase();
    }
    is_word_of_secret(name) || words.iter().any(|word| SECRETS.contains(&word.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(line: &str) -> Option<String> {
        match read_line(line, true) {
            Line::Words(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn a_sentence_is_shown_without_what_could_be_a_password() {
        for line in [
            "# never less than 3",
            "// changed by the release script, do not edit",
            "/* keep in sync with ../web/values.yml */",
            "; the port of the old server, see https://example.org/docs/ports.html#web",
            "# TODO: remove this after 2026-12-31",
            "# do not change: the update needs v1.27.0-rc1 on x86, IPv6 and 512Mi",
            "# -- Number of pods (helm-docs)",
            "# --- Database ---",
            "# Database",
            "# `maxReplicas` has to be higher",
            "# \"low\" or \"high\", 30s after 05:30",
            "# nicht löschen, das braucht der Drucker",
            "# DEPRECATED",
            "# For the web server:",
            "# OpenSSL and PostgreSQL need runAsNonRoot, clusterIPs and maxReplicaCount",
            "# the healthcheck of the MySQL server on GitHub, iOS and macOS",
        ] {
            assert_eq!(shown(line).as_deref(), Some(line));
        }
        for (line, expected) in [
            ("# do not go back to hunter2 again", "# do not go back to ... again"),
            (
                "# the server uses admin:swordfish for now",
                "# the server uses ... for now",
            ),
            (
                "# start it with -pswordfish on the server",
                "# start it with ... on the server",
            ),
            ("# the id is dGhpc2lzYXNlY3JldA there", "# the id is ... there"),
            ("# the id is aGVsbGhkIHdvcmxkIG there", "# the id is ... there"),
            ("# the login is ltErcKSYh for all", "# the login is ... for all"),
            ("# the id is KHLXMhfZUQTXngPVLJOf there", "# the id is ... there"),
            ("# the id is mtbwjwrlblmo there", "# the id is ... there"),
            ("# ask ada@example.org before a change", "# ask ... before a change"),
            ("# see https://ada:swordfish@example.org for it", "# see ... for it"),
        ] {
            assert_eq!(shown(line).as_deref(), Some(expected));
        }
    }

    #[test]
    fn a_line_of_a_file_and_an_old_value_are_not_shown() {
        for line in [
            "# swordfish:",
            "# port: swordfish",
            "#port: swordfish",
            "# DB_USER=swordfish",
            "# export DB_USER=swordfish",
            "# user = swordfish",
            "# user = \"never swordfish\"",
            "# - swordfish",
            "#- never swordfish",
            "# - name: swordfish",
            "# \"swordfish\",",
            "// \"a\": \"never tell swordfish\",",
            "# [swordfish, b]",
            "# {a: swordfish}",
            "# user \"swordfish\" {",
            "# {{ .Values.swordfish }}",
            "# my user: swordfish",
            "# the user has to be: swordfish",
            "# was swordfish",
            "# it was swordfish",
            "# old: swordfish",
            "# old value never swordfish",
            "# the password is swordfish",
            "# dbPassword swordfish",
            "# das Passwort ist swordfish",
            "# hunter2",
            "# 5",
        ] {
            assert_eq!(shown(line), None, "{line}");
        }
        // beside a value, a single word is most often the old one
        assert_eq!(read_line("# swordfish", false), Line::Unsure);
        assert_eq!(read_line("# v4.6.2", false), Line::Words("# v4.6.2".into()));
        assert_eq!(read_line("# ----", false), Line::Empty);
    }

    #[test]
    fn a_comment_can_ask_for_care() {
        for (line, care) in [
            ("# never less than 3", Care::Warning),
            ("# must match the name in web.yml", Care::Warning),
            ("# keep in sync with web.yml", Care::Warning),
            ("# Don\u{2019}t use this on Fridays", Care::Warning),
            ("# the port, never change it", Care::Ban),
            ("# changed by the release script, do not edit", Care::Ban),
            ("# please don't touch", Care::Ban),
            ("# This must not be changed.", Care::Ban),
            ("# do not manually edit", Care::Ban),
            ("# generated by the build", Care::Ban),
            ("# This list is auto-generated", Care::Ban),
            // these tell something else
            ("# for services that do not start", Care::Nothing),
            ("# the ones that don't change", Care::Nothing),
            ("# a name is generated from the release", Care::Nothing),
            ("# this never fires", Care::Nothing),
            ("# what we must know", Care::Nothing),
            ("# mustard and nevertheless", Care::Nothing),
        ] {
            assert_eq!(care_of(line, false), care, "{line}");
        }
        assert_eq!(
            care_of("# never fires", true),
            Care::Nothing,
            "the sentence began above"
        );
    }

    #[test]
    fn names_of_secrets_are_known() {
        for name in [
            "password",
            "DB_PASS",
            "apiKey",
            "api-key",
            "authToken",
            "salt",
            "Kennwort",
            "client_secret",
        ] {
            assert!(is_name_of_secret(name), "{name}");
        }
        for name in ["author", "monkey", "bypass", "replicas", "compass", "spin"] {
            assert!(!is_name_of_secret(name), "{name}");
        }
    }
}
