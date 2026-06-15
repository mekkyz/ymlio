//! One spelling for words that every program reads as the same, such as `False` and `false`.

use ymlio_core::reader::{Form, Meaning, read};

pub(super) fn one_spelling(word: &str) -> (Form, Option<String>) {
    let reading = read(word);
    if reading.is_ambiguous() {
        return (reading.form, None);
    }
    match reading.yaml12 {
        Meaning::Boolean(value) => (reading.form, Some(value.to_string())),
        Meaning::Integer(Some(number)) => (Form::Integer, Some(number.to_string())),
        Meaning::Float(number) if !number.is_finite() => (reading.form, Some(number.to_string())),
        Meaning::Float(_) => (reading.form, shortest_number(word)),
        _ => (reading.form, None),
    }
}

/// The form that the same value has in YAML.
pub(super) fn form_in_toml(meaning: Meaning) -> Form {
    match meaning {
        Meaning::Boolean(_) => Form::Boolean,
        Meaning::Integer(_) => Form::Integer,
        Meaning::Float(number) if number.is_nan() => Form::NotANumber,
        Meaning::Float(number) if number.is_infinite() => Form::Infinity,
        Meaning::Float(_) => Form::Fraction,
        Meaning::Date => Form::Date,
        _ => Form::Text,
    }
}

/// Digits and a power of ten. A `f64` would round them.
fn shortest_number(word: &str) -> Option<String> {
    let (sign, word) = match word.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", word.strip_prefix('+').unwrap_or(word)),
    };
    let (number, power) = word.split_once(['e', 'E']).unwrap_or((word, "0"));
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let power = power
        .parse::<i64>()
        .ok()?
        .checked_sub(i64::try_from(part.len()).ok()?)?;
    let digits = format!("{whole}{part}");
    let digits = digits.trim_start_matches('0');
    let short = digits.trim_end_matches('0');
    if short.is_empty() {
        return Some(format!("{sign}0"));
    }
    let power = power.checked_add(i64::try_from(digits.len() - short.len()).ok()?)?;
    Some(format!("{sign}{short}e{power}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_every_program_reads_as_the_same_have_one_spelling() {
        for (one, two) in [
            ("False", "false"),
            ("TRUE", "true"),
            ("1.0", "1.00"),
            ("+1.50", "1.5"),
            (".5", "0.50"),
            ("1.5e+3", "1500.0"),
            ("0x1F", "31"),
            ("+3", "3"),
            (".inf", ".INF"),
            (".nan", ".NaN"),
        ] {
            assert_eq!(one_spelling(one), one_spelling(two), "{one} {two}");
        }
        for (one, two) in [
            ("1", "1.0"),
            ("-0.0", "0.0"),
            ("010", "10"),
            ("010", "8"),
            ("yes", "true"),
            ("Yes", "yes"),
            ("1_000", "1000"),
            ("1e3", "1000.0"),
            ("1.1", "1.10000000000000000001"),
            ("-.inf", ".inf"),
        ] {
            let full = |word: &str| {
                let (form, other) = one_spelling(word);
                (form, other.unwrap_or_else(|| word.to_string()))
            };
            assert_ne!(full(one), full(two), "{one} {two}");
        }
    }
}
