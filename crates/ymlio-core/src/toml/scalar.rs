//! Single values of TOML.

use crate::tree::{Node, Style};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Type {
    Text,
    Boolean,
    Integer,
    Float,
    Time,
}

impl Type {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Type::Text => "a text",
            Type::Boolean => "true or false",
            Type::Integer => "a whole number",
            Type::Float => "a number with a fraction",
            Type::Time => "a date or a time",
        }
    }
}

/// The type of a scalar as it is written. `None` if it is no valid value.
pub(crate) fn type_of(raw: &str) -> Option<Type> {
    let number = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    match raw {
        _ if raw.starts_with(['"', '\'']) => Some(Type::Text),
        "true" | "false" => Some(Type::Boolean),
        _ if matches!(number, "inf" | "nan") || is_float(number) => Some(Type::Float),
        _ if is_decimal(number) => raw.replace('_', "").parse::<i64>().is_ok().then_some(Type::Integer),
        _ if is_other_integer(raw) => Some(Type::Integer),
        _ if is_time(raw) => Some(Type::Time),
        _ => None,
    }
}

/// Digits with single underscores between them.
fn is_digits(text: &str, is_digit: impl Fn(u8) -> bool) -> bool {
    text.split('_')
        .all(|part| !part.is_empty() && part.bytes().all(&is_digit))
}

fn is_decimal(text: &str) -> bool {
    is_digits(text, |byte| byte.is_ascii_digit()) && (text == "0" || !text.starts_with('0'))
}

fn is_other_integer(text: &str) -> bool {
    let (digits, base) = match (
        text.strip_prefix("0x"),
        text.strip_prefix("0o"),
        text.strip_prefix("0b"),
    ) {
        (Some(digits), _, _) => (digits, 16),
        (_, Some(digits), _) => (digits, 8),
        (_, _, Some(digits)) => (digits, 2),
        _ => return false,
    };
    is_digits(digits, |byte| char::from(byte).is_digit(base))
        && i64::from_str_radix(&digits.replace('_', ""), base).is_ok()
}

fn is_float(text: &str) -> bool {
    let any = |text: &str| is_digits(text, |byte| byte.is_ascii_digit());
    let (number, exponent) = match text.split_once(['e', 'E']) {
        Some((number, exponent)) => (number, Some(exponent)),
        None => (text, None),
    };
    let has_exponent = exponent.is_some();
    let is_exponent = exponent.is_none_or(|exponent| any(exponent.strip_prefix(['+', '-']).unwrap_or(exponent)));
    is_exponent
        && match number.split_once('.') {
            Some((whole, fraction)) => is_decimal(whole) && any(fraction),
            None => has_exponent && is_decimal(number),
        }
}

fn is_time(text: &str) -> bool {
    let Some((date, rest)) = text.split_at_checked(10).filter(|(date, _)| is_date(date)) else {
        return is_clock(text);
    };
    let Some(rest) = rest.strip_prefix(['T', 't', ' ']) else {
        return rest.is_empty() && !date.is_empty();
    };
    if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        return is_clock(clock);
    }
    match rest.rfind(['+', '-']).and_then(|sign| rest.split_at_checked(sign)) {
        Some((clock, zone)) => {
            let zone = zone.get(1..).unwrap_or_default();
            is_clock(clock) && zone.len() == 5 && is_clock(zone)
        }
        None => is_clock(rest),
    }
}

/// A number with exactly so many digits, in a range.
fn between(text: Option<&str>, digits: usize, least: u32, most: u32) -> Option<u32> {
    let text = text.filter(|text| text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))?;
    text.parse().ok().filter(|number| (least..=most).contains(number))
}

fn is_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let (year, month) = (between(parts.next(), 4, 0, 9999), between(parts.next(), 2, 1, 12));
    let (Some(year), Some(month)) = (year, month) else {
        return false;
    };
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if is_leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    between(parts.next(), 2, 1, days).is_some() && parts.next().is_none()
}

fn is_clock(text: &str) -> bool {
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    let mut parts = clock.split(':');
    let has_start = between(parts.next(), 2, 0, 23).is_some() && between(parts.next(), 2, 0, 59).is_some();
    let second = parts.next();
    let is_fraction =
        |fraction: &str| !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit()) && second.is_some();
    has_start
        && (second.is_none() || between(second, 2, 0, 60).is_some())
        && parts.next().is_none()
        && fraction.is_none_or(is_fraction)
}

/// The same time in one spelling: with `T`, `Z` and seconds, and without zeros at the end of a fraction.
pub(crate) fn one_time(raw: &str) -> String {
    let text = raw.to_ascii_uppercase().replace(' ', "T");
    let (date, clock) = match text.split_once('T') {
        Some((date, clock)) => (format!("{date}T"), clock),
        None if text.contains(':') => (String::new(), text.as_str()),
        None => return text,
    };
    let zone = clock.find(['Z', '+', '-']).unwrap_or(clock.len());
    let (clock, zone) = clock.split_at(zone);
    let zone = if zone == "+00:00" { "Z" } else { zone };
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let seconds = if clock.len() == "10:20".len() { ":00" } else { "" };
    let fraction = fraction.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{date}{clock}{seconds}{point}{fraction}{zone}")
}

/// The text of a scalar. Anything but a text stays as it is written.
pub(crate) fn value<'text>(node: &Node, raw: &'text str) -> Cow<'text, str> {
    let quote = match node.style {
        Style::Single => "'",
        Style::Double => "\"",
        Style::Plain => return Cow::Borrowed(raw),
        _ => return Cow::Borrowed(""),
    };
    let is_long = raw.len() >= 6 && raw.starts_with(&quote.repeat(3));
    let marks = if is_long { 3 } else { 1 };
    let inside = raw.get(marks..raw.len().saturating_sub(marks)).unwrap_or_default();
    let inside = if is_long {
        let first = inside.strip_prefix("\r\n").or_else(|| inside.strip_prefix('\n'));
        first.unwrap_or(inside)
    } else {
        inside
    };
    let inside = if inside.contains('\r') {
        Cow::Owned(inside.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(inside)
    };
    if node.style == Style::Double && inside.contains('\\') {
        Cow::Owned(unescaped(&inside).unwrap_or_default())
    } else {
        inside
    }
}

/// `None` for an escape that TOML does not have.
pub(crate) fn unescaped(text: &str) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        result.push_str(before);
        let mut letters = after.chars();
        let letter = letters.next()?;
        rest = letters.as_str();
        let digits = match letter {
            'b' => Ok('\x08'),
            't' => Ok('\t'),
            'n' => Ok('\n'),
            'f' => Ok('\x0C'),
            'r' => Ok('\r'),
            'e' => Ok('\x1B'),
            '"' | '\\' => Ok(letter),
            'x' => Err(2),
            'u' => Err(4),
            'U' => Err(8),
            // a \ at the end of a line joins it with the next text
            ' ' | '\t' | '\r' | '\n' => {
                let (blanks, _) = after.split_at(after.find('\n')?);
                if !blanks.trim().is_empty() {
                    return None;
                }
                rest = after.trim_start_matches([' ', '\t', '\r', '\n']);
                continue;
            }
            _ => return None,
        };
        match digits {
            Ok(letter) => result.push(letter),
            Err(count) => {
                let (digits, after) = rest.split_at_checked(count)?;
                let is_number = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
                let number = is_number.then(|| u32::from_str_radix(digits, 16).ok())??;
                result.push(char::from_u32(number)?);
                rest = after;
            }
        }
    }
    result.push_str(rest);
    Some(result)
}

/// How a text is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Quotes {
    pub(crate) is_literal: bool,
    pub(crate) is_long: bool,
}

/// `"`, for a new text.
pub(crate) const NORMAL: Quotes = Quotes {
    is_literal: false,
    is_long: false,
};

impl Quotes {
    pub(crate) fn of(raw: &str) -> Quotes {
        Quotes {
            is_literal: raw.starts_with('\''),
            is_long: raw.len() >= 6 && (raw.starts_with("'''") || raw.starts_with("\"\"\"")),
        }
    }
}

/// Writes a text in the wanted quotes, or in `"` if it does not fit there.
pub(crate) fn written(text: &str, quotes: Quotes, newline: &str) -> String {
    let has_lines = text.contains('\n');
    // a long text would mix \r with the line breaks of the file
    let is_long = (quotes.is_long || has_lines) && !text.contains('\r');
    let is_control = |letter: char| letter.is_control() && letter != '\t' && !(is_long && letter == '\n');
    let has_control = text.contains(is_control);
    if quotes.is_literal && !has_control {
        if is_long && !text.contains("'''") && !text.ends_with('\'') {
            let first = if has_lines { newline } else { "" };
            return format!("'''{first}{}'''", text.replace('\n', newline));
        }
        if !is_long && !text.contains('\'') {
            return format!("'{text}'");
        }
    }
    basic(text, is_long, newline)
}

/// Writes a text in `"`.
fn basic(text: &str, is_long: bool, newline: &str) -> String {
    let has_lines = is_long && text.contains('\n');
    let is_control = |letter: char| letter.is_control() && letter != '\t';
    let mut result = String::with_capacity(text.len() + 8);
    result.push_str(if is_long { "\"\"\"" } else { "\"" });
    if has_lines {
        result.push_str(newline);
    }
    let mut quotes_before = 0;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let is_quote = letter == '"';
        // three quotes, or one at the end, would close the text
        let must_escape = !is_long || quotes_before == 2 || letters.peek().is_none();
        match letter {
            '"' if must_escape => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' if is_long => result.push_str(newline),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' if !is_long => result.push_str("\\t"),
            _ if is_control(letter) => result.push_str(&format!("\\u{:04X}", u32::from(letter))),
            _ => result.push(letter),
        }
        quotes_before = if is_quote && !must_escape { quotes_before + 1 } else { 0 };
    }
    result.push_str(if is_long { "\"\"\"" } else { "\"" });
    result
}

pub(crate) fn is_bare_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// A key as it has to be written.
pub(crate) fn written_key(key: &str) -> String {
    if is_bare_key(key) {
        return key.to_string();
    }
    let fits_as_it_is = !key.contains('\'') && !key.contains(char::is_control);
    if key.contains(['"', '\\']) && fits_as_it_is {
        return format!("'{key}'");
    }
    basic(key, false, "\n")
}
