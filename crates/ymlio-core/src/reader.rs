//! How programs read an unquoted word. Quoting, lint, `why` and the proof all use this one table.

/// What a word is read as.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Meaning {
    /// The word itself.
    Text,
    /// No value.
    Null,
    /// True or false.
    Boolean(bool),
    /// A whole number, `None` if it does not fit into 128 bits.
    Integer(Option<i128>),
    /// A fraction, rounded to 64 bits.
    Float(f64),
    /// A date, with or without a time.
    Date,
    /// `<<`, which merges the keys of another map.
    Merge,
    /// `=`, which some programs refuse.
    Default,
}

impl Meaning {
    /// The tag of this type.
    pub fn tag(self) -> &'static str {
        match self {
            Meaning::Text => "tag:yaml.org,2002:str",
            Meaning::Null => "tag:yaml.org,2002:null",
            Meaning::Boolean(_) => "tag:yaml.org,2002:bool",
            Meaning::Integer(_) => "tag:yaml.org,2002:int",
            Meaning::Float(_) => "tag:yaml.org,2002:float",
            Meaning::Date => "tag:yaml.org,2002:timestamp",
            Meaning::Merge => "tag:yaml.org,2002:merge",
            Meaning::Default => "tag:yaml.org,2002:value",
        }
    }

    pub(crate) fn is_same(self, other: Meaning) -> bool {
        match (self, other) {
            (Meaning::Float(one), Meaning::Float(two)) => one.to_bits() == two.to_bits(),
            _ => self == other,
        }
    }
}

/// The form of a word, one for each row of [`TABLE`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Form {
    /// `null`, `~` or nothing at all.
    Null,
    /// `true` and `false`.
    Boolean,
    /// `yes`, `no`, `on` and `off`.
    Switch,
    /// `y` and `n`.
    Letter,
    /// `<<`
    Merge,
    /// `=`
    Default,
    /// `12`
    Integer,
    /// `010`, which is 8 or 10.
    LeadingZero,
    /// `089`, which cannot be octal.
    LeadingZeroDecimal,
    /// `1_000`
    Underscores,
    /// `0o17`
    Octal,
    /// `0x1F`
    Hexadecimal,
    /// `-0x1F` or `0x1_F`
    OldHexadecimal,
    /// `0b101`
    Binary,
    /// `12:30:00`
    Base60,
    /// `01:30`
    Base60LeadingZero,
    /// `1:30.5`
    Base60Fraction,
    /// `1.10`
    Fraction,
    /// `1_000.5`
    FractionUnderscores,
    /// `1e3`
    Exponent,
    /// `.inf`
    Infinity,
    /// `.nan`
    NotANumber,
    /// `2001-12-14`
    Date,
    /// `2001-1-1`
    ShortDate,
    /// `1,000`
    Commas,
    /// `yEs`
    OddCase,
    /// `0XF`, `-_1` and `1_0e3`
    OddNumber,
    /// Text with U+0085, U+2028 or U+2029, which are line breaks in YAML 1.1.
    OldBreak,
    /// Everything else.
    Text,
}

/// What a word is read as, before its value is known.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Type {
    Text,
    Null,
    Boolean,
    Integer,
    Float,
    Date,
    Merge,
    Default,
    /// The same word in lower case.
    AsSmall,
    Number,
}

/// A row of the [`TABLE`].
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The form that the row describes.
    pub form: Form,
    /// Words of this form.
    pub examples: &'static [&'static str],
    /// Only some programs read it this way, others read it as text.
    pub is_rare: bool,
    yaml11: Type,
    yaml12: Type,
    is_match: fn(&str) -> bool,
}

/// All words that at least one program does not read as text. The first matching row counts.
#[rustfmt::skip]
pub const TABLE: &[Row] = &[
    row(Form::Null,                &["", "~", "null", "NULL"],       Type::Null,    Type::Null,    is_null),
    row(Form::Boolean,             &["true", "False", "TRUE"],       Type::Boolean, Type::Boolean, is_boolean),
    row(Form::Switch,              &["yes", "No", "ON", "off"],      Type::Boolean, Type::Text,    is_switch),
    rare(Form::Letter,             &["y", "N"],                      Type::Boolean, Type::Text,    is_letter),
    row(Form::Merge,               &["<<"],                          Type::Merge,   Type::Text,    |word| word == "<<"),
    rare(Form::Default,            &["="],                           Type::Default, Type::Text,    |word| word == "="),
    row(Form::Integer,             &["0", "12", "-7", "+3"],         Type::Integer, Type::Integer, is_integer),
    row(Form::LeadingZero,         &["010", "-0644"],                Type::Integer, Type::Integer, is_leading_zero),
    row(Form::LeadingZeroDecimal,  &["089", "08"],                   Type::Text,    Type::Integer, is_leading_zero_decimal),
    row(Form::Underscores,         &["1_000", "0_7"],                Type::Integer, Type::Text,    is_underscores),
    row(Form::Octal,               &["0o17"],                        Type::Text,    Type::Integer, is_octal),
    row(Form::Hexadecimal,         &["0x1F"],                        Type::Integer, Type::Integer, is_hexadecimal),
    row(Form::OldHexadecimal,      &["-0x1F", "0x1_F"],              Type::Integer, Type::Text,    is_old_hexadecimal),
    row(Form::Binary,              &["0b101", "-0b1_0"],             Type::Integer, Type::Text,    is_binary),
    row(Form::Base60,              &["12:30:00", "-1:30", "22:22"],  Type::Integer, Type::Text,    is_base60),
    rare(Form::Base60LeadingZero,  &["01:30", "00:30"],              Type::Integer, Type::Text,    is_base60_leading_zero),
    row(Form::Base60Fraction,      &["190:20:30.15", "0:30.5"],      Type::Float,   Type::Text,    is_base60_fraction),
    row(Form::Fraction,            &["1.10", "-.5", "1.5e+3"],       Type::Float,   Type::Float,   is_fraction),
    row(Form::FractionUnderscores, &["1_000.5", "1._5"],             Type::Float,   Type::Text,    is_fraction_underscores),
    row(Form::Exponent,            &["1e3", "1.5E3", "12e-4"],       Type::Text,    Type::Float,   is_exponent),
    row(Form::Infinity,            &[".inf", "-.INF"],               Type::Float,   Type::Float,   is_infinity),
    row(Form::NotANumber,          &[".nan", ".NaN"],                Type::Float,   Type::Float,   is_not_a_number),
    row(Form::Date,                &["2001-12-14", "2001-12-14 21:59:43.1 Z"], Type::Date, Type::Text, is_date),
    rare(Form::ShortDate,          &["2001-1-1"],                    Type::Date,    Type::Text,    is_short_date),
    rare(Form::Commas,             &["1,000", "12,345.5", "0_9"],    Type::Number,  Type::Text,    is_commas),
    rare(Form::OddCase,            &["yEs", "tRUE", "nULL", ".iNf"], Type::AsSmall, Type::Text,    is_odd_case),
    rare(Form::OddNumber,          &["0XF", "-_1", "1_0e3", "0O7"],  Type::Number,  Type::Text,    is_odd_number),
    rare(Form::OldBreak,           &["a\u{85}b", "\u{2028}"],        Type::Text,    Type::Text,    has_old_break),
];

const fn row(
    form: Form,
    examples: &'static [&'static str],
    yaml11: Type,
    yaml12: Type,
    is_match: fn(&str) -> bool,
) -> Row {
    Row {
        form,
        examples,
        is_rare: false,
        yaml11,
        yaml12,
        is_match,
    }
}

const fn rare(
    form: Form,
    examples: &'static [&'static str],
    yaml11: Type,
    yaml12: Type,
    is_match: fn(&str) -> bool,
) -> Row {
    Row {
        is_rare: true,
        ..row(form, examples, yaml11, yaml12, is_match)
    }
}

/// How programs read a word.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    /// The row of the table, or [`Form::Text`].
    pub form: Form,
    /// YAML 1.1, such as PyYAML and Ruby.
    pub yaml11: Meaning,
    /// YAML 1.2, such as the npm library `yaml`.
    pub yaml12: Meaning,
    /// Only some programs read it this way, others read it as text.
    pub is_rare: bool,
}

impl Reading {
    pub(crate) const OLD_BREAK: Reading = Reading {
        form: Form::OldBreak,
        is_rare: true,
        ..Reading::TEXT
    };

    /// Text for every program, such as anything in quotes.
    pub const TEXT: Reading = Reading {
        form: Form::Text,
        yaml11: Meaning::Text,
        yaml12: Meaning::Text,
        is_rare: false,
    };

    /// True if a program reads something other than text, so that quotes make a difference.
    pub fn needs_quotes(&self) -> bool {
        self.form != Form::Text
    }

    /// True if programs disagree.
    pub fn is_ambiguous(&self) -> bool {
        self.is_rare || !self.yaml11.is_same(self.yaml12)
    }
}

/// Looks up an unquoted word in the [`TABLE`].
pub fn read(word: &str) -> Reading {
    let may_match = match word.as_bytes().first() {
        None => true,
        Some(b'0'..=b'9' | b'+' | b'-' | b'.' | b'~' | b'<' | b'=') => true,
        // the longest word with letters is false
        Some(first) => word.len() <= 5 && b"nNtTfFyYoO".contains(first) || !word.is_ascii(),
    };
    let Some(row) = TABLE.iter().find(|row| may_match && (row.is_match)(word)) else {
        return Reading::TEXT;
    };
    Reading {
        form: row.form,
        yaml11: meaning(word, row, row.yaml11, true),
        yaml12: meaning(word, row, row.yaml12, false),
        is_rare: row.is_rare,
    }
}

fn meaning(word: &str, row: &Row, kind: Type, is_yaml11: bool) -> Meaning {
    match kind {
        Type::Text => Meaning::Text,
        Type::Null => Meaning::Null,
        Type::Boolean => Meaning::Boolean(matches!(
            word.to_ascii_lowercase().as_str(),
            "true" | "yes" | "on" | "y"
        )),
        Type::Integer => Meaning::Integer(integer(word, is_yaml11 && row.form != Form::Base60LeadingZero)),
        Type::Number if is_whole(word) => Meaning::Integer(integer(word, !word.contains(['8', '9']))),
        Type::Float | Type::Number => Meaning::Float(float(word)),
        Type::Date => Meaning::Date,
        Type::Merge => Meaning::Merge,
        Type::Default => Meaning::Default,
        Type::AsSmall => read(&word.to_ascii_lowercase()).yaml11,
    }
}

fn unsigned(word: &str) -> &str {
    word.strip_prefix(['-', '+']).unwrap_or(word)
}

fn consists_of(word: &str, is_kind: impl Fn(u8) -> bool) -> bool {
    !word.is_empty() && word.bytes().all(is_kind)
}

fn is_digit(byte: u8) -> bool {
    byte.is_ascii_digit()
}

fn is_digit_or_underscore(byte: u8) -> bool {
    byte.is_ascii_digit() || byte == b'_'
}

fn starts_with_digit(word: &str) -> bool {
    word.starts_with(|first: char| first.is_ascii_digit())
}

fn is_null(word: &str) -> bool {
    matches!(word, "" | "~" | "null" | "Null" | "NULL")
}

fn is_boolean(word: &str) -> bool {
    matches!(word, "true" | "True" | "TRUE" | "false" | "False" | "FALSE")
}

fn is_switch(word: &str) -> bool {
    matches!(
        word,
        "yes" | "Yes" | "YES" | "no" | "No" | "NO" | "on" | "On" | "ON" | "off" | "Off" | "OFF"
    )
}

fn is_letter(word: &str) -> bool {
    matches!(word, "y" | "Y" | "n" | "N")
}

fn is_odd_case(word: &str) -> bool {
    let small = word.to_ascii_lowercase();
    small != word
        && (is_null(&small) || is_boolean(&small) || is_switch(&small) || is_infinity(&small) || small == ".nan")
}

fn is_integer(word: &str) -> bool {
    let digits = unsigned(word);
    digits == "0" || consists_of(digits, is_digit) && !digits.starts_with('0')
}

fn is_leading_zero(word: &str) -> bool {
    let digits = unsigned(word);
    digits.len() > 1 && digits.starts_with('0') && consists_of(digits, |byte| matches!(byte, b'0'..=b'7'))
}

fn is_leading_zero_decimal(word: &str) -> bool {
    let digits = unsigned(word);
    digits.len() > 1 && digits.starts_with('0') && consists_of(digits, is_digit)
}

fn is_underscores(word: &str) -> bool {
    let digits = unsigned(word);
    if digits.starts_with('0') {
        return consists_of(digits, |byte| matches!(byte, b'0'..=b'7' | b'_'));
    }
    starts_with_digit(digits) && consists_of(digits, is_digit_or_underscore)
}

fn is_octal(word: &str) -> bool {
    word.strip_prefix("0o")
        .is_some_and(|digits| consists_of(digits, |byte| matches!(byte, b'0'..=b'7')))
}

fn is_hexadecimal(word: &str) -> bool {
    word.strip_prefix("0x")
        .is_some_and(|digits| consists_of(digits, |byte| byte.is_ascii_hexdigit()))
}

fn is_old_hexadecimal(word: &str) -> bool {
    let is_kind = |byte: u8| byte.is_ascii_hexdigit() || byte == b'_';
    unsigned(word)
        .strip_prefix("0x")
        .is_some_and(|digits| consists_of(digits, is_kind))
}

fn is_binary(word: &str) -> bool {
    unsigned(word)
        .strip_prefix("0b")
        .is_some_and(|digits| consists_of(digits, |byte| matches!(byte, b'0' | b'1' | b'_')))
}

/// Base 60, such as `190:20:30`: the parts after the first are below 60.
fn is_base60_number(word: &str) -> bool {
    let mut parts = word.split(':');
    let is_first = parts
        .next()
        .is_some_and(|first| starts_with_digit(first) && consists_of(first, is_digit_or_underscore));
    let is_part = |part: &str| match part.as_bytes() {
        [one] => is_digit(*one),
        [ten, one] => matches!(ten, b'0'..=b'5') && is_digit(*one),
        _ => false,
    };
    is_first && word.contains(':') && parts.all(is_part)
}

fn is_base60(word: &str) -> bool {
    is_base60_number(unsigned(word)) && !unsigned(word).starts_with('0')
}

fn is_base60_leading_zero(word: &str) -> bool {
    is_base60_number(unsigned(word))
}

fn is_base60_fraction(word: &str) -> bool {
    let parts = unsigned(word).split_once('.');
    parts.is_some_and(|(whole, part)| is_base60_number(whole) && part.bytes().all(is_digit_or_underscore))
}

/// What Ruby makes of a number with colons, where the first part always means hours. `None` for all other words.
pub(crate) fn number_in_ruby(word: &str) -> Option<Meaning> {
    const SECONDS: [u16; 3] = [3600, 60, 1];
    let is_whole = is_base60_number(unsigned(word));
    if !is_whole && !is_base60_fraction(word) {
        return None;
    }
    if word.split(':').count() > SECONDS.len() {
        return Some(Meaning::Text);
    }
    let parts = word.split(':').zip(SECONDS);
    Some(if is_whole {
        let parts = parts.map(|(part, seconds)| integer(part, false)?.checked_mul(seconds.into()));
        Meaning::Integer(parts.reduce(|sum, part| sum?.checked_add(part?)).flatten())
    } else {
        Meaning::Float(parts.map(|(part, seconds)| float(part) * f64::from(seconds)).sum())
    })
}

/// `None` if no digits follow the `e`.
fn split_exponent(word: &str) -> Option<(&str, Option<&str>)> {
    let Some((number, exponent)) = word.split_once(['e', 'E']) else {
        return Some((word, None));
    };
    consists_of(unsigned(exponent), is_digit).then_some((number, Some(exponent)))
}

/// Matches `1.5`, `1.` and `.5`.
fn is_around_point(word: &str, is_kind: fn(u8) -> bool) -> bool {
    let Some((whole, part)) = word.split_once('.') else {
        return false;
    };
    let is_whole = whole.is_empty() && starts_with_digit(part) || starts_with_digit(whole);
    is_whole && whole.bytes().chain(part.bytes()).all(is_kind)
}

/// In YAML 1.1 an exponent needs a sign.
fn is_old_fraction(word: &str, is_kind: fn(u8) -> bool) -> bool {
    split_exponent(unsigned(word)).is_some_and(|(number, exponent)| {
        is_around_point(number, is_kind) && exponent.is_none_or(|exponent| exponent.starts_with(['-', '+']))
    })
}

fn is_fraction(word: &str) -> bool {
    is_old_fraction(word, is_digit)
}

fn is_fraction_underscores(word: &str) -> bool {
    is_old_fraction(word, is_digit_or_underscore)
}

fn is_exponent(word: &str) -> bool {
    split_exponent(unsigned(word)).is_some_and(|(number, exponent)| {
        exponent.is_some() && (consists_of(number, is_digit) || is_around_point(number, is_digit))
    })
}

fn is_infinity(word: &str) -> bool {
    matches!(unsigned(word), ".inf" | ".Inf" | ".INF")
}

fn is_not_a_number(word: &str) -> bool {
    matches!(word, ".nan" | ".NaN" | ".NAN")
}

/// Ruby allows commas in numbers, and the npm library allows `0_9`.
fn is_commas(word: &str) -> bool {
    let digits = unsigned(word);
    if !digits.contains(',') {
        return starts_with_digit(digits) && digits.bytes().all(is_digit_or_underscore);
    }
    if let Some((whole, part)) = digits.split_once('.') {
        let is_whole =
            starts_with_digit(whole) && whole.bytes().all(|byte| is_digit_or_underscore(byte) || byte == b',');
        return is_whole && is_old_fraction(&format!("0.{part}"), is_digit);
    }
    let is_grouped = digits.split([',', '_']).all(|group| consists_of(group, is_digit));
    let without_commas = digits.replace(',', "");
    let has_prefix = digits.starts_with("0x") && is_old_hexadecimal(&without_commas)
        || digits.starts_with("0b") && is_binary(&without_commas);
    let is_octal = digits.starts_with('0') && digits.bytes().all(|byte| matches!(byte, b'0'..=b'7' | b'_' | b','));
    has_prefix || is_octal || is_grouped && !digits.starts_with('0')
}

/// Only the Go library reads these: any underscore after the first character, and `0X`, `0O` and `0B`.
fn is_odd_number(word: &str) -> bool {
    let plain = word.replace('_', "").to_ascii_lowercase();
    let digits = unsigned(&plain);
    if word.starts_with('_') || !digits.starts_with(|first: char| first.is_ascii_digit() || first == '.') {
        return false;
    }
    is_whole(digits) && (is_integer(digits) || is_leading_zero_decimal(digits) || has_base(digits))
        || is_exponent(digits)
        || is_fraction(digits)
}

fn has_base(digits: &str) -> bool {
    is_hexadecimal(digits) || is_octal(digits) || is_binary(digits)
}

fn is_whole(word: &str) -> bool {
    let is_hexadecimal = matches!(unsigned(word).as_bytes(), [b'0', b'x' | b'X', ..]);
    is_hexadecimal || !word.contains(['.', 'e', 'E'])
}

/// U+0085, U+2028 and U+2029 are line breaks in YAML 1.1 only.
pub fn is_old_break(character: char) -> bool {
    matches!(character, '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// True if YAML 1.1 sees a line break that YAML 1.2 does not.
pub fn has_old_break(text: &str) -> bool {
    !text.is_ascii() && text.contains(is_old_break)
}

/// Takes up to `most` digits, or fails if there are fewer than `least`.
fn take_digits(word: &str, least: usize, most: usize) -> Option<&str> {
    let count = word.bytes().take(most).take_while(u8::is_ascii_digit).count();
    if count >= least { word.get(count..) } else { None }
}

fn after_date(word: &str, fewest_digits: usize) -> Option<&str> {
    let rest = take_digits(word, 4, 4)?.strip_prefix('-')?;
    let rest = take_digits(rest, fewest_digits, 2)?.strip_prefix('-')?;
    take_digits(rest, fewest_digits, 2)
}

/// Skips the blanks or the `T` between date and time.
fn before_time(rest: &str) -> Option<&str> {
    let after_blanks = rest.trim_start_matches([' ', '\t']);
    if after_blanks.len() < rest.len() {
        Some(after_blanks)
    } else {
        rest.strip_prefix(['T', 't'])
    }
}

fn after_date_and_time(word: &str, fewest_digits: usize) -> Option<&str> {
    let rest = before_time(after_date(word, 1)?)?;
    let rest = take_digits(rest, 1, 2)?.strip_prefix(':')?;
    let rest = take_digits(rest, fewest_digits, 2)?.strip_prefix(':')?;
    let rest = take_digits(rest, fewest_digits, 2)?;
    Some(rest.strip_prefix('.').map_or(rest, |part| {
        part.trim_start_matches(|digit: char| digit.is_ascii_digit())
    }))
}

/// Nothing, `Z`, or hours with optional minutes.
fn is_time_zone(rest: &str) -> bool {
    let zone = rest.trim_start_matches([' ', '\t']);
    if rest.is_empty() || zone == "Z" {
        return true;
    }
    let Some(after) = zone.strip_prefix(['-', '+']).and_then(|zone| take_digits(zone, 1, 2)) else {
        return false;
    };
    after.is_empty() || after.strip_prefix(':').and_then(|rest| take_digits(rest, 2, 2)) == Some("")
}

fn is_date(word: &str) -> bool {
    after_date(word, 2) == Some("") || after_date_and_time(word, 2).is_some_and(is_time_zone)
}

/// Single digits, or a time zone without a colon.
fn is_short_date(word: &str) -> bool {
    let is_short_zone = |rest: &str| {
        let zone = rest.trim_start_matches([' ', '\t']).strip_prefix(['-', '+']);
        zone.and_then(|zone| take_digits(zone, 4, 4)) == Some("")
    };
    let rest = after_date_and_time(word, 1);
    after_date(word, 1) == Some("") || rest.is_some_and(|rest| is_time_zone(rest) || is_short_zone(rest))
}

fn digits_to_number(digits: &str, base: u32, is_negative: bool) -> Option<i128> {
    let mut number: i128 = 0;
    for digit in digits.chars().filter_map(|character| character.to_digit(base)) {
        number = number.checked_mul(base.into())?.checked_add(digit.into())?;
    }
    if is_negative {
        number.checked_neg()
    } else {
        Some(number)
    }
}

fn integer(word: &str, zero_means_octal: bool) -> Option<i128> {
    let digits = unsigned(word);
    let is_negative = word.starts_with('-');
    if digits.contains(':') {
        let parts = digits.split(':').map(|part| digits_to_number(part, 10, false));
        let number = parts
            .reduce(|sum, part| sum?.checked_mul(60)?.checked_add(part?))
            .flatten()?;
        return if is_negative {
            number.checked_neg()
        } else {
            Some(number)
        };
    }
    let digits = digits.replace(['_', ','], "").to_ascii_lowercase();
    let (base, digits) = match digits.split_at_checked(2) {
        Some(("0x", digits)) => (16, digits),
        Some(("0o", digits)) => (8, digits),
        Some(("0b", digits)) => (2, digits),
        _ if zero_means_octal && digits.starts_with('0') => (8, digits.as_str()),
        _ => (10, digits.as_str()),
    };
    digits_to_number(digits, base, is_negative)
}

fn float(word: &str) -> f64 {
    let digits = unsigned(word);
    let number = match digits.to_ascii_lowercase().as_str() {
        ".inf" => f64::INFINITY,
        ".nan" => f64::NAN,
        digits => {
            let parse = |part: &str| part.replace(['_', ','], "").parse::<f64>().unwrap_or(0.0);
            digits.split(':').fold(0.0, |sum, part| sum * 60.0 + parse(part))
        }
    };
    if word.starts_with('-') { -number } else { number }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_is_in_its_own_row() {
        for row in TABLE {
            assert!(!row.examples.is_empty());
            for example in row.examples {
                assert_eq!(read(example).form, row.form, "{example}");
                assert!(read(example).needs_quotes(), "{example}");
            }
        }
    }

    /// The answers of PyYAML 6.0.3, Psych 5.1.2 (Ruby), yaml 2.9.1 (npm) and yaml 4.0.0 (Go).
    #[test]
    fn words_are_read_as_other_programs_read_them() {
        use Meaning::{Boolean, Date, Default, Float, Integer, Merge, Null, Text};
        let whole = |number| Integer(Some(number));
        let cases = [
            ("~", Null, Null),
            ("True", Boolean(true), Boolean(true)),
            ("on", Boolean(true), Text),
            ("No", Boolean(false), Text),
            ("n", Boolean(false), Text),
            ("yEs", Boolean(true), Text),
            ("nULL", Null, Text),
            ("<<", Merge, Text),
            ("=", Default, Text),
            ("+12", whole(12), whole(12)),
            ("010", whole(8), whole(10)),
            ("-010", whole(-8), whole(-10)),
            ("089", Text, whole(89)),
            ("1_000", whole(1000), Text),
            ("0_7", whole(7), Text),
            ("0_9", whole(9), Text),
            ("0o17", Text, whole(15)),
            ("0x1F", whole(31), whole(31)),
            ("-0x1F", whole(-31), Text),
            ("0b101", whole(5), Text),
            ("12:30:00", whole(45000), Text),
            ("-1:30", whole(-90), Text),
            ("01:30", whole(90), Text),
            ("08:30", whole(510), Text),
            ("1:30.5", Float(90.5), Text),
            ("1.10", Float(1.1), Float(1.1)),
            ("-.5", Float(-0.5), Float(-0.5)),
            ("1.5e+3", Float(1500.0), Float(1500.0)),
            ("1.5e3", Text, Float(1500.0)),
            ("1e3", Text, Float(1000.0)),
            ("1_0.5", Float(10.5), Text),
            ("-.INF", Float(f64::NEG_INFINITY), Float(f64::NEG_INFINITY)),
            ("2001-12-14", Date, Text),
            ("2001-12-14t21:59:43.10-05:00", Date, Text),
            ("2003-07-16 14:28:11.223300000 Z", Date, Text),
            ("2001-1-1", Date, Text),
            ("1,000", whole(1000), Text),
            ("1,000.5", Float(1000.5), Text),
            ("0,17", whole(15), Text),
            ("0x1,f", whole(31), Text),
            ("0XF", whole(15), Text),
            ("-0O17", whole(-15), Text),
            ("0B1_1", whole(3), Text),
            ("-_1", whole(-1), Text),
            ("1_0e3", Float(10_000.0), Text),
            ("2_.5E1", Float(25.0), Text),
            ("a\u{2028}b", Text, Text),
            ("2001-12-14 21:59:43.10 +0530", Date, Text),
            (
                "123456789012345678901234567890123456789012",
                Integer(None),
                Integer(None),
            ),
        ];
        for (word, yaml11, yaml12) in cases {
            let found = read(word);
            assert_eq!((found.yaml11, found.yaml12), (yaml11, yaml12), "{word}");
        }
    }

    /// The answers of Psych 3.1.0 and 5.1.2.
    #[test]
    fn numbers_with_colons_are_read_as_ruby_reads_them() {
        use Meaning::{Float, Integer, Text};
        let whole = |number| Some(Integer(Some(number)));
        for (word, expected) in [
            ("22:22", whole(80520)),
            ("-1:30", whole(-1800)),
            ("-0:30", whole(1800)),
            ("+1:30", whole(5400)),
            ("01:30", whole(5400)),
            ("1_0:30", whole(37800)),
            ("12:30:00", whole(45000)),
            ("190:20:30", whole(685_230)),
            ("0:30.5", Some(Float(1830.0))),
            ("-1:30.5", Some(Float(-1770.0))),
            ("190:20:30.15", Some(Float(685_230.15))),
            ("1:2:3:4", Some(Text)),
            ("1:60", None),
            ("1230", None),
        ] {
            assert_eq!(number_in_ruby(word), expected, "{word}");
        }
    }

    #[test]
    fn other_words_are_text_for_everybody() {
        let words = "hello nothing a:b v1.2 1.2.0 192.168.1.1 -x + - . +. -+1 1-2 1+2 8080:80 1:60 12:3x 1: 0o8 0x 0b 0b2 0xg \
            1e 1e+ 1e+3.5 inf nan -.nan === <<< ~~ null0 20-12-14 2001-12 2001/12/14 12001-12-14 2001-12-14x ,1 3, 2001-12-14T21:59 _1 e3 größe ja \
            1,_0 09,2 1,5_ 4,._ --1 _0XF 0X 0Xg -_ +_x 1_e 0_x ½ １２";
        for word in words.split(' ') {
            assert!(
                !read(word).needs_quotes() && !read(word).is_ambiguous(),
                "{word} is read as {:?}",
                read(word)
            );
        }
    }

    #[test]
    fn programs_agree_or_not() {
        for word in ["12", "true", "1.5", ".nan", "null", "0x1F"] {
            assert!(!read(word).is_ambiguous(), "{word}");
        }
        for word in ["010", "089", "no", "y", "1e3", "12:30", "0o7", "2001-12-14", "1,000"] {
            assert!(read(word).is_ambiguous(), "{word}");
        }
    }
}
