//! Unquoted words that are read as something else.

use super::{Rule, shorten};
use crate::reader::{Form, Meaning, Reading, number_in_ruby};

/// `key` is the closest key above the word.
pub(crate) fn check(word: &str, reading: &Reading, key: &str, is_key: bool) -> Option<(Rule, String, String)> {
    let shown = shorten(word);
    let in_quotes = format!("Write \"{shown}\" in quotes");
    let digits = unsigned(word);
    let has_exponent = word.contains(['e', 'E']);
    let has_leading_zero = digits.starts_with('0') && digits.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
    match reading.form {
        Form::Switch => {
            let value = reading.yaml11 == Meaning::Boolean(true);
            let message = format!("Programs with YAML 1.1 read {word} as {value}, others read it as text.");
            let fix = if is_key {
                format!("{in_quotes}.")
            } else {
                format!("{in_quotes} if it is a text, or {value} if it is a switch.")
            };
            Some((Rule::BooleanWord, message, fix))
        }
        Form::Base60 | Form::Base60Fraction => {
            let is_other_in_ruby = number_in_ruby(word).is_some_and(|ruby| !ruby.is_same(reading.yaml11));
            let number = number(reading.yaml11);
            let number = match number.strip_prefix("the number ").filter(|_| is_other_in_ruby) {
                Some(digits) => format!("a number, such as {digits}"),
                None => number,
            };
            let message = format!("Programs with YAML 1.1 read {shown} as {number}.");
            Some((Rule::Base60, message, format!("{in_quotes}.")))
        }
        Form::LeadingZero | Form::LeadingZeroDecimal if is_file_mode(word, key) => None,
        Form::LeadingZero | Form::LeadingZeroDecimal => {
            let fix = format!("{in_quotes} if it is a text, or without the zero if it is a number.");
            Some((Rule::LeadingZero, leading_zero(&shown, reading), fix))
        }
        Form::Fraction if has_leading_zero && !has_exponent => {
            let short = without_last_zeros(digits.trim_start_matches('0'));
            let short = if short.starts_with('.') || short.is_empty() {
                format!("0{short}")
            } else {
                short.to_string()
            };
            let message = format!("This is read as a number, so {shown} becomes {short}.");
            let fix = format!("{in_quotes} if it is a text, or without the zero if it is a number.");
            Some((Rule::LeadingZero, message, fix))
        }
        Form::Fraction if !has_exponent && word.ends_with('0') && is_like_version(word, key, is_key) => {
            let short = without_last_zeros(word);
            let can = if short.contains('.') { "becomes" } else { "can become" };
            let message = format!("This is read as a number, so {shown} {can} {}.", shorten(short));
            Some((
                Rule::LostZero,
                message,
                format!("{in_quotes} if it is a version or a name."),
            ))
        }
        Form::Integer => {
            let rounded = rounded(reading.yaml12)?;
            let message = format!("JavaScript and other programs that round large numbers read {shown} as {rounded}.");
            Some((Rule::RoundedNumber, message, format!("{in_quotes} if it is an id.")))
        }
        Form::Exponent
        | Form::Underscores
        | Form::Octal
        | Form::OldHexadecimal
        | Form::Binary
        | Form::FractionUnderscores => {
            let (version, meaning) = as_number(reading);
            let message = format!(
                "Programs with YAML {version} read {shown} as {}, others read it as text.",
                number(meaning)
            );
            let fix = match for_all_programs(word, reading.form, meaning) {
                Some(number) => format!("{in_quotes} if it is a text, or {number} if it is a number."),
                None => format!("{in_quotes}."),
            };
            Some((Rule::NumberOrText, message, fix))
        }
        _ => None,
    }
}

/// False if the value could also be a number or a switch that all programs read alike.
pub(super) fn has_only_quotes(rule: Rule, word: &str, reading: &Reading) -> bool {
    match rule {
        Rule::LostZero | Rule::Base60 | Rule::RoundedNumber => true,
        Rule::NumberOrText => for_all_programs(word, reading.form, as_number(reading).1).is_none(),
        _ => false,
    }
}

/// The version of YAML that reads a number, and which one.
fn as_number(reading: &Reading) -> (&'static str, Meaning) {
    match reading.yaml11 {
        Meaning::Text => ("1.2", reading.yaml12),
        meaning => ("1.1", meaning),
    }
}

fn unsigned(word: &str) -> &str {
    word.strip_prefix(['-', '+']).unwrap_or(word)
}

fn number(meaning: Meaning) -> String {
    match meaning {
        Meaning::Integer(Some(number)) => format!("the number {number}"),
        Meaning::Float(number) if number.is_infinite() => "an infinite number".into(),
        Meaning::Float(number) => format!("the number {}", show_float(number)),
        _ => "a number".into(),
    }
}

pub(crate) fn show_float(number: f64) -> String {
    if number == 0.0 || (1e-6..1e21).contains(&number.abs()) {
        number.to_string()
    } else {
        format!("{number:e}")
    }
}

/// The same number in a notation that every program reads.
fn for_all_programs(word: &str, form: Form, meaning: Meaning) -> Option<String> {
    if form == Form::Exponent {
        let (digits, exponent) = word.split_once(['e', 'E'])?;
        let point = if digits.contains('.') { "" } else { ".0" };
        let sign = if exponent.starts_with(['-', '+']) { "" } else { "+" };
        let is_finite = matches!(meaning, Meaning::Float(number) if number.is_finite());
        return is_finite.then(|| format!("{digits}{point}e{sign}{exponent}"));
    }
    match meaning {
        Meaning::Integer(Some(number)) => Some(number.to_string()),
        Meaning::Float(_) => Some(word.replace('_', "")),
        _ => None,
    }
}

/// The value after rounding to 64 bits, `None` if it stays the same.
fn rounded(meaning: Meaning) -> Option<String> {
    let Meaning::Integer(Some(number)) = meaning else {
        return matches!(meaning, Meaning::Integer(None)).then(|| "another number".into());
    };
    let rounded = number as f64;
    // some different numbers are displayed the same way
    let is_same = rounded as i128 == number || rounded.to_string() == number.to_string();
    (!is_same).then(|| rounded.to_string())
}

fn leading_zero(word: &str, reading: &Reading) -> String {
    match (reading.yaml11, reading.yaml12) {
        (Meaning::Text, Meaning::Integer(Some(number))) => {
            format!("Some programs read {word} as the number {number}, others as text.")
        }
        (Meaning::Integer(Some(one)), Meaning::Integer(Some(two))) if one == two => {
            format!("This is read as a number, so {word} becomes {one}.")
        }
        (Meaning::Integer(Some(octal)), Meaning::Integer(Some(number))) => {
            format!("Programs with YAML 1.1 read {word} as the octal number {octal}, others as {number}.")
        }
        _ => format!("This is read as a number, so {word} loses the zero at the start."),
    }
}

fn is_file_mode(word: &str, key: &str) -> bool {
    const WORDS: [&str; 8] = [
        "mode",
        "modes",
        "permission",
        "permissions",
        "perm",
        "perms",
        "umask",
        "chmod",
    ];
    let is_mode = (3..=5).contains(&word.len()) && word.bytes().all(|byte| matches!(byte, b'0'..=b'7'));
    is_mode && words(key).iter().any(|word| WORDS.contains(&word.as_str()))
}

fn without_last_zeros(text: &str) -> &str {
    let short = text.trim_end_matches('0');
    short.strip_suffix('.').unwrap_or(short)
}

/// False for amounts such as `price: 2.50` and `ratio: 1.0`.
fn is_like_version(word: &str, key: &str, is_key: bool) -> bool {
    let Some((whole, part)) = word.split_once('.') else {
        return false;
    };
    if !whole.starts_with(|first: char| first.is_ascii_digit()) {
        return false;
    }
    let words = words(key);
    let has = |known: &[&str]| words.iter().any(|word| known.contains(&word.as_str()));
    if is_version_key(&words) {
        return true;
    }
    // such as tag_ratio, which is not a tag
    if !is_key && has(AMOUNTS) {
        return false;
    }
    if has(RELEASES) {
        return true;
    }
    let is_percentage = whole.parse().is_ok_and(|whole: u32| (90..=100).contains(&whole));
    if whole.starts_with('0') || !is_key && is_percentage && has(GOALS) {
        return false;
    }
    let mut digits = part.bytes();
    let is_usual = part.len() > 1 && digits.next() != Some(b'0') && digits.all(|digit| digit == b'0');
    is_key || is_usual
}

/// True for keys such as `minVersion` and `image_tag`.
pub(super) fn is_about_versions(key: &str) -> bool {
    let words = words(key);
    is_version_key(&words) || words.iter().any(|word| RELEASES.contains(&word.as_str()))
}

/// True for a number such as `99.99` that is not a version.
pub(super) fn is_amount(word: &str) -> bool {
    let Some((whole, part)) = unsigned(word).split_once('.') else {
        return false;
    };
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number(whole) && is_number(part) && part.len() == 2 && whole.parse().is_ok_and(|whole: u64| whole > 40)
}

const RELEASES: &[&str] = &["tag", "tags", "release", "releases"];

/// Keys of percentages such as `sla: 99.90`.
const GOALS: &[&str] = &[
    "availability",
    "goal",
    "goals",
    "sla",
    "slo",
    "target",
    "targets",
    "uptime",
];

#[rustfmt::skip]
const AMOUNTS: &[&str] = &[
    "amount", "angle", "area", "average", "avg", "balance", "budget", "capacity", "charge", "coefficient", "cost",
    "costs", "cpu", "cpus", "current", "delay", "density", "depth", "diameter", "discount", "distance", "duration",
    "efficiency", "energy", "factor", "fee", "flow", "frequency", "gain", "height", "hours", "interval", "lat",
    "latency", "latitude", "length", "lng", "lon", "longitude", "mass", "max", "maximum", "mean", "median", "mem",
    "memory", "min", "minimum", "minutes", "multiplier", "offset", "opacity", "p", "percent", "percentage",
    "position", "power", "pressure", "price", "prices", "quantity", "radius", "rate", "ratio", "salary", "scale",
    "score", "seconds", "size", "speed", "step", "sum", "tax", "temperature", "thickness", "threshold", "timeout",
    "tolerance", "total", "velocity", "voltage", "volume", "weight", "width", "x", "y", "z",
];

fn is_version_key(words: &[String]) -> bool {
    words.iter().any(|word| match word.as_str() {
        "ver" => true,
        "conversion" | "inversion" | "diversion" | "reversion" => false,
        word => word.ends_with("version") || word.ends_with("versions"),
    })
}

/// Splits keys such as `python-version`, `defaultMode` and `CPU_LIMIT`.
fn words(key: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut is_after_small = false;
    for letter in key.chars() {
        if is_after_small && letter.is_uppercase() || !letter.is_alphabetic() {
            words.push(String::new());
        }
        is_after_small = letter.is_lowercase();
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphabetic()) {
            word.extend(letter.to_lowercase());
        }
    }
    words
}
